"""Compare overlapping, strided f32 stage tensors from one decoder experiment."""
import itertools
import math
import struct


def compare(left, right, frames, start=0):
    """Return bit mismatches for matching coordinates; reject ambiguous layouts."""
    for tensor in (left, right):
        shape, strides, axis, data = tensor
        if len(shape) != 4 or len(strides) != 4 or not 0 <= axis < 4:
            raise ValueError('invalid rank or time axis')
        if any(type(n) is not int or n <= 0 for n in shape):
            raise ValueError('invalid shape')
        if any(type(n) is not int or n <= 0 or n % 4 for n in strides):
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
    if (type(start) is not int or start < 0 or type(frames) is not int
            or frames <= 0 or start + frames > min(ls[la], rs[ra])):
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
        index = tuple(i + start if axis == la else i for axis, i in enumerate(index))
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


def compare_codec_frames(left, right, *, start_frame, end_frame, units_per_frame, origin_frame):
    """Compare only an explicit input-frame interval with validated time mapping.

    The caller must establish that the mapping is valid for both captured stages.
    Nonfinite results must be treated as inconclusive by the caller.
    """
    if any(type(v) is not int for v in (start_frame, end_frame, units_per_frame, origin_frame)):
        raise ValueError('non-integer time mapping')
    if origin_frame < 0 or start_frame < origin_frame or end_frame <= start_frame or units_per_frame <= 0:
        raise ValueError('invalid time mapping')
    return compare(left, right, (end_frame - start_frame) * units_per_frame,
                   start=(start_frame - origin_frame) * units_per_frame)


def compare_captures(left, right, *, start_frame, end_frame):
    """Validate supplied stage metadata before comparing aligned codec frames."""
    required = ('label', 'dtype', 'byte_order', 'time_axis', 'origin_frame', 'units_per_frame')
    if any(k not in left or k not in right for k in required):
        raise ValueError('missing stage metadata')
    if any(left[k] != right[k] for k in required):
        raise ValueError('incompatible stage metadata')
    if not isinstance(left['label'], str) or not left['label']:
        raise ValueError('invalid stage label')
    if left['dtype'] != 'f32' or left['byte_order'] != 'little':
        raise ValueError('unsupported tensor encoding')
    try:
        tensors = [(item['shape'], item['strides'], item['time_axis'], item['data'])
                   for item in (left, right)]
    except KeyError as error:
        raise ValueError('missing tensor metadata') from error
    for item in (left, right):
        try:
            n = item['input_frames']
            axis = item['time_axis']
            origin = item['origin_frame']
            units = item['units_per_frame']
            shape = item['shape']
            if (type(n) is not int or type(axis) is not int or type(origin) is not int
                    or type(units) is not int or not 0 <= axis < 4 or len(shape) != 4
                    or n <= origin or origin < 0 or units <= 0
                    or shape[axis] != (n - origin) * units):
                raise ValueError('unsupported stage time geometry')
        except (KeyError, TypeError) as error:
            raise ValueError('missing or invalid stage time geometry') from error
    if not all(isinstance(item[3], bytes) for item in tensors):
        raise ValueError('tensor payload must be immutable bytes')
    result = compare_codec_frames(*tensors, start_frame=start_frame, end_frame=end_frame,
                                  units_per_frame=left['units_per_frame'],
                                  origin_frame=left['origin_frame'])
    if result[-1]:
        raise ValueError('nonfinite stage is inconclusive')
    return result
