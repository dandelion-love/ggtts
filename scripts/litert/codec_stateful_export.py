import argparse, os, torch, litert_torch
from litert_torch.generative.quantize import quant_recipes
from codec_stateful_prototype import shared, Stateful

torch.set_num_threads(4)
parser=argparse.ArgumentParser(description='Export an experimental explicit-state block codec.')
parser.add_argument('recipe'); parser.add_argument('snapshot'); parser.add_argument('out')
args=parser.parse_args()
decoder=shared.load_decoder(args.recipe,args.snapshot); shared.apply_gpu_fixes(decoder)
model=Stateful(decoder).eval()
codes=torch.zeros(1,16,16,dtype=torch.int32); pos=torch.tensor(0,dtype=torch.int32)
with torch.inference_mode():
    _,_,state=model.run(codes,pos)
print('STATE_COUNT',len(state),'STATE_BYTES',sum(t.numel()*t.element_size() for t in state),flush=True)
out=args.out
converter=litert_torch.signature('b16',model,(codes,pos,*state))
converter=converter.signature('t16',shared.CodecDecode(decoder).eval(),(codes,))
converter=converter.signature('gpufix1',shared.Marker().eval(),(torch.zeros(1,dtype=torch.int32),))
converter.convert(quant_config=quant_recipes.full_fp16_recipe()).export(out)
print('EXPORTED',out,os.path.getsize(out),flush=True)
