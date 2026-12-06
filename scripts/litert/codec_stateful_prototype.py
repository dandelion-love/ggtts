"""Experimental CPU reference for a fixed-block Qwen codec with explicit state.

This reference also supplies the experimental LiteRT export; it is not a production runtime.
"""
import argparse, json
from pathlib import Path
import torch
import torch.nn.functional as F

import codec_export_shared as shared

class Stateful(torch.nn.Module):
    def __init__(self, decoder):
        super().__init__(); self.d = decoder

    def run(self, codes, position, states=None):
        previous=[] if states is None else list(states)
        next_state=[]; initial=[]; idx=0
        def slot(z):
            nonlocal idx
            initial.append(torch.zeros_like(z))
            value = torch.zeros_like(z) if states is None else previous[idx]
            idx += 1
            return value
        def conv(layer, x):
            pad=layer.padding
            if pad == 0: return layer.conv(x)
            # All decoder causal convolutions have stride 1.
            assert layer.stride == 1
            old=slot(x.new_zeros((x.shape[0],x.shape[1],pad)))
            v=torch.cat((old,x),dim=-1)
            next_state.append(v[:,:,-pad:])
            return layer.conv(v)
        def trans(layer,x):
            tail=layer.right_pad
            if not tail: return layer.conv(x)
            raw=layer.conv(x)
            old=slot(raw.new_zeros((raw.shape[0],raw.shape[1],tail)))
            body=raw[:,:,:-tail]
            body=torch.cat((body[:,:,:tail]+old,body[:,:,tail:]),dim=-1)
            bias=layer.conv.bias.view(1,-1,1) if layer.conv.bias is not None else 0
            next_state.append(raw[:,:,-tail:]-bias)
            return body
        def rot(x,cos,sin):
            a,b=x.chunk(2,dim=-1)
            return x*cos + torch.cat((-b,a),dim=-1)*sin
        d=self.d; hidden=conv(d.pre_conv,d.quantizer.decode(codes)).transpose(1,2)
        tr=d.pre_transformer; h=tr.input_proj(hidden); n=h.shape[1]; keep=tr.config.sliding_window-1
        pos=position.to(torch.int32)+torch.arange(n,device=h.device,dtype=torch.int32)
        inv=tr.rotary_emb.inv_freq
        freq=pos.to(torch.float32).view(-1,1)*inv.view(1,-1)
        emb=torch.cat((freq,freq),dim=-1); cos=emb.cos().view(1,1,n,-1); sin=emb.sin().view(1,1,n,-1)
        keys_pos=position.to(torch.int32)-keep+torch.arange(keep+n,device=h.device,dtype=torch.int32)
        mask=(keys_pos.view(1,-1)>=0)&(keys_pos.view(1,-1)<=pos.view(-1,1))&(keys_pos.view(1,-1)>pos.view(-1,1)-tr.config.sliding_window)
        for layer in tr.layers:
            residual=h; x=layer.input_layernorm(h); a=layer.self_attn; dim=a.head_dim
            q=a.q_proj(x).view(1,n,-1,dim).transpose(1,2)
            k=a.k_proj(x).view(1,n,-1,dim).transpose(1,2)
            v=a.v_proj(x).view(1,n,-1,dim).transpose(1,2)
            q=rot(q,cos,sin); k=rot(k,cos,sin)
            pk=slot(k.new_zeros((1,k.shape[1],keep,dim))); pv=slot(v.new_zeros((1,v.shape[1],keep,dim)))
            kk=torch.cat((pk,k),dim=2); vv=torch.cat((pv,v),dim=2)
            next_state.extend((kk[:,:,-keep:,:],vv[:,:,-keep:,:]))
            groups=a.num_key_value_groups
            if groups != 1:
                kk=kk.repeat_interleave(groups,dim=1); vv=vv.repeat_interleave(groups,dim=1)
            weights=torch.matmul(q,kk.transpose(-1,-2))*a.scaling
            weights=torch.where(mask.view(1,1,n,keep+n),weights,weights.new_full((),-1e4))
            z=torch.matmul(torch.softmax(weights,dim=-1),vv).transpose(1,2).reshape(1,n,-1)
            h=residual+layer.self_attn_layer_scale(a.o_proj(z))
            h=h+layer.mlp_layer_scale(layer.mlp(layer.post_attention_layernorm(h)))
        h=tr.output_proj(tr.norm(h)).transpose(1,2)
        for up,block in d.upsample:
            h=trans(up,h)
            residual=h; x=conv(block.dwconv,h); x=block.norm(x.permute(0,2,1)).permute(0,2,1)
            h=residual+block._pw2(block.act(block._pw1(x)))
        h=conv(d.decoder[0],h)
        for block in d.decoder[1:-2]:
            x=block.block; h=trans(x[1],x[0](h))
            for unit in x[2:]:
                residual=h; h=unit.act1(h); h=conv(unit.conv1,h); h=unit.act2(h); h=conv(unit.conv2,h); h=h+residual
        h=conv(d.decoder[-1],d.decoder[-2](h)).clamp(-1,1)
        assert states is None or idx==len(previous)
        return h, tuple(next_state), tuple(initial)
    def forward(self,codes,position,*states):
        audio,new,_=self.run(codes,position,states)
        return (audio,*new)

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('recipe'); parser.add_argument('snapshot'); parser.add_argument('codes')
    parser.add_argument('--output',help='optional .pt file for the reference and reconstructed samples')
    parser.add_argument('--block-frames',type=int,default=16)
    args=parser.parse_args()
    if args.block_frames < 1: parser.error('block size must be positive')
    torch.set_num_threads(4)
    decoder=shared.load_decoder(args.recipe,args.snapshot); shared.apply_gpu_fixes(decoder)
    model=Stateful(decoder).eval()
    x=json.loads(Path(args.codes).read_text().splitlines()[0]); frames=x['frames']
    codes=torch.tensor(x['codes'],dtype=torch.int32).reshape(1,frames,16).transpose(1,2)
    with torch.inference_mode():
        ref=decoder(codes)
        size=args.block_frames; samples_per_frame=ref.shape[-1]//frames
        initial=F.pad(codes[:,:,:size],(0,max(0,size-frames)))
        _,_,state=model.run(initial,torch.tensor(0))
        out=[]
        for start in range(0,frames,size):
            block=codes[:,:,start:start+size]; actual=block.shape[-1]
            if actual<size: block=F.pad(block,(0,size-actual))
            audio,state,_=model.run(block,torch.tensor(start),state)
            out.append(audio[:,:,:actual*samples_per_frame])
        got=torch.cat(out,dim=-1); diff=(got-ref).abs()
        print('frames',frames,'states',len(state),'state_bytes',sum(s.numel()*s.element_size() for s in state),'samples',got.numel(),'max',diff.max().item(),'mean',diff.mean().item(),flush=True)
        if args.output: torch.save({'got':got,'ref':ref},args.output)
if __name__=='__main__': main()
