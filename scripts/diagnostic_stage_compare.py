"""Compare overlapping, strided f32 stage tensors from one decoder experiment."""
import itertools
import math
import struct


def compare(left, right, frames):
    """Return bit mismatches for matching coordinates; reject ambiguous layouts."""
    for tensor in (left, right):
        shape, strides, axis, data = tensor
        if len(shape) != 4 or len(strides) != 4 or not 0 <= axis < 4:
            raise ValueError('invalid rank or time axis')
        if any(not isinstance(n, int) or n <= 0 for n in shape):
            raise ValueError('invalid shape')
        if any(not isinstance(n, int) or n <= 0 or n % 4 for n in strides):
            raise ValueError('invalid f32 strides')
        span = 4
        for stride, length in sorted((s, n) for n, s in zip(shape, strides) if n > 1):
            if stride < span:
                raise ValueError('overlapping tensor layout')
            span += (length - 1) * stride
        if sum((n - 1) * s for n, s in zip(shape, strides)) + 4 > len(data):
            raise ValueError('short tensor data')
    ls, lb, la, ld = left
    rs, rb, ra, rd = right
    if la != ra or any(ls[i] != rs[i] for i in range(4) if i != la):
        raise ValueError('incompatible coordinates')
    if not isinstance(frames, int) or frames <= 0 or frames > min(ls[la], rs[ra]):
        raise ValueError('invalid overlap')
    dims = list(ls)
    dims[la] = frames
    if math.prod(dims) > 16_000_000:
        raise ValueError('comparison exceeds bounded work')
    count = 0
    first = None
    first_time = None
    max_abs = 0.0
    nonfinite = False
    for index in itertools.product(*(range(n) for n in dims)):
        lo = sum(i * s for i, s in zip(index, lb))
        ro = sum(i * s for i, s in zip(index, rb))
        lbytes, rbytes = ld[lo:lo + 4], rd[ro:ro + 4]
        lv, rv = struct.unpack('<f', lbytes)[0], struct.unpack('<f', rbytes)[0]
        if not math.isfinite(lv) or not math.isfinite(rv):
            nonfinite = True
        elif abs(lv - rv) > max_abs:
            max_abs = abs(lv - rv)
        if lbytes != rbytes:
            count += 1
            if first is None:
                first = index
            if first_time is None or index[la] < first_time:
                first_time = index[la]
    return count, first, first_time, max_abs, nonfinite
