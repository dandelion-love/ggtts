import argparse,json
from pathlib import Path
import numpy as np
from ai_edge_litert.interpreter import Interpreter
parser=argparse.ArgumentParser(description='Prepare zero state and frame-major codes for the experimental Android probe.')
parser.add_argument('model'); parser.add_argument('codes'); parser.add_argument('out')
args=parser.parse_args(); p=Path(args.out); p.mkdir(parents=True,exist_ok=True)
i=Interpreter(model_path=args.model,num_threads=4)
d=i.get_signature_runner('b16').get_input_details()
for n in range(2,39):
 v=d[f'args_{n}']; assert v['dtype']==np.float32
 np.zeros(v['shape'],dtype='<f4').tofile(p/f'state-{n}.bin')
codes=json.loads(Path(args.codes).read_text().splitlines()[0])
assert codes['codebooks']==16 and len(codes['codes'])==codes['frames']*16
np.asarray(codes['codes'],dtype='<i4').tofile(p/'full.bin')
print('created',37,'states',flush=True)
