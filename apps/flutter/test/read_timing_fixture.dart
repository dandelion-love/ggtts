/// Annotated two-piece replay from #1037 artifact 2.
/// Sample rate, frames, lengths, and final duration are test values.
const annotatedTwoPieceTrace = '''
{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"r0","origin":"read_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"r0","piece_id":"p0","order":0,"chars":18,"planned_arrival":{"kind":"unsupported"}}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"r0","piece_id":"p1","order":1,"chars":5,"planned_arrival":{"kind":"unsupported"}}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r0","piece_id":"p0","stage":"delivery","status":"observed","offset_ms":7464}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r0","piece_id":"p1","stage":"delivery","status":"observed","offset_ms":11981}
{"format":"ggtts-read-timing/1","ev":"piece_delivery","read_id":"r0","piece_id":"p0","order":0,"offset_ms":7464,"frames":8,"stop":"eos","decoded_samples":3660,"decoded_sample_rate":1000,"trim_lead_samples":0,"trim_tail_samples":0,"sample_rate":1000,"delivered_samples":3660,"ranges":[{"kind":"retained","start":0,"end":3660}]}
{"format":"ggtts-read-timing/1","ev":"piece_delivery","read_id":"r0","piece_id":"p1","order":1,"offset_ms":11981,"frames":4,"stop":"eos","decoded_samples":857,"decoded_sample_rate":1000,"trim_lead_samples":0,"trim_tail_samples":0,"sample_rate":1000,"delivered_samples":857,"ranges":[{"kind":"retained","start":0,"end":857}]}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r0","status":"completed","delivered_samples":4517}
''';
