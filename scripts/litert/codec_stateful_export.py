import argparse, hashlib, os, torch, litert_torch
from litert_torch.generative.quantize import quant_recipes
from codec_stateful_prototype import shared, Stateful

torch.set_num_threads(4)
parser=argparse.ArgumentParser(description='Export an experimental explicit-state block codec.')
parser.add_argument('recipe'); parser.add_argument('snapshot'); parser.add_argument('out')
parser.add_argument('--expected-codec-sha256', help='refuse codec weights that do not match this SHA-256')
parser.add_argument('--block-frames', type=int, default=16)
parser.add_argument('--frames', type=int, nargs='*', default=[],
                    help='optional whole-window sizes; default exports only the stateful block')
args=parser.parse_args()
if args.block_frames < 1 or any(n < 1 for n in args.frames) or len(set(args.frames)) != len(args.frames):
    parser.error('block and window sizes must be positive; windows must be distinct')
if args.expected_codec_sha256:
    expected=args.expected_codec_sha256.lower()
    if len(expected)!=64 or any(c not in '0123456789abcdef' for c in expected):
        parser.error('expected codec SHA-256 must be 64 hexadecimal characters')
    digest=hashlib.sha256()
    with open(os.path.join(args.snapshot,'speech_tokenizer','model.safetensors'),'rb') as source:
        for block in iter(lambda: source.read(1024*1024),b''):
            digest.update(block)
    if digest.hexdigest()!=expected:
        parser.error('codec weight SHA-256 does not match --expected-codec-sha256')
decoder=shared.load_decoder(args.recipe,args.snapshot); shared.apply_gpu_fixes(decoder)
model=Stateful(decoder).eval()
codes=torch.zeros(1,16,args.block_frames,dtype=torch.int32); pos=torch.tensor(0,dtype=torch.int32)
with torch.inference_mode():
    _,_,state=model.run(codes,pos)
print('STATE_COUNT',len(state),'STATE_BYTES',sum(t.numel()*t.element_size() for t in state),flush=True)
out=args.out
converter=litert_torch.signature(f'b{args.block_frames}',model,(codes,pos,*state))
for n in sorted(args.frames):
    sample=torch.zeros(1,16,n,dtype=torch.int32)
    converter=converter.signature(f't{n}',shared.CodecDecode(decoder).eval(),(sample,))
converter=converter.signature('gpufix1',shared.Marker().eval(),(torch.zeros(1,dtype=torch.int32),))
converter.convert(quant_config=quant_recipes.full_fp16_recipe()).export(out)
print('EXPORTED',out,os.path.getsize(out),flush=True)
