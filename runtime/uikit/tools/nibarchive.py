#!/usr/bin/env python3
"""nibarchive.py - read and write the compiled "NIBArchive" nib container.

    nibarchive.py dump <file.nib> [--max N]       print header, classes, keys, objects as JSON
    nibarchive.py stats <file.nib>...             one summary line per file
    nibarchive.py encode <graph.json> <out.nib>   write a NIBArchive from a JSON object graph

Format (documented in runtime/uikit/NIB.md; verified by decoding compiled nibs that ship in
/System/Applications/*.app on macOS 26, read in place - no Apple file is copied or redistributed):

  header  "NIBArchive" (10 bytes), int32 LE 1, int32 LE coder version (10 observed),
          then 8 uint32 LE: objectCount, objectsOffset, keyCount, keysOffset,
                            valueCount, valuesOffset, classNameCount, classNamesOffset
  varint  7 bits per byte, little-endian groups; the high bit marks the LAST byte (the inverse of
          LEB128's continuation bit)
  object  varint classNameIndex, varint firstValueIndex, varint valueCount   (values are contiguous)
  key     varint byteLength, UTF-8 bytes (no terminator)
  value   varint keyIndex, uint8 type, payload:
            0 int8, 1 int16 LE, 2 int32 LE, 3 int64 LE, 4 true (none), 5 false (none),
            6 float32 LE, 7 float64 LE, 8 data (varint length + bytes), 9 nil (none),
            10 object reference (uint32 LE object index)
  class   varint byteLength (including the NUL), varint extraCount, extraCount x int32 LE
          (fallback class indexes), bytes ending in NUL
  Object 0 is the root ("NSObject" holding the IB.objectdata / UINib* keys). Arrays and
  dictionaries are objects whose values use the key "UINibEncoderEmptyKey" (or "NS.objects"
  in AppKit nibs) once per element; strings are NSString objects whose "NS.bytes" value is data.

JSON graph for encode: {"classes": [...names], "objects": [{"class": name, "values":
[[key, type, value], ...]}]} with type one of int, bool, float, double, data(hex|utf8:...),
nil, ref (object index), string (sugar: becomes a ref to a new NSString object).
"""
import json
import struct
import sys

MAGIC = b'NIBArchive'


def read_varint(b, o):
    v = shift = 0
    while True:
        c = b[o]
        o += 1
        v |= (c & 0x7F) << shift
        shift += 7
        if c & 0x80:
            return v, o


def write_varint(v):
    out = bytearray()
    while True:
        c = v & 0x7F
        v >>= 7
        if v == 0:
            out.append(c | 0x80)
            return bytes(out)
        out.append(c)


def parse(b):
    if b[:10] != MAGIC:
        raise ValueError('not a NIBArchive')
    fmt, coder = struct.unpack_from('<ii', b, 10)
    (no, oo, nk, ko, nv, vo, nc, co) = struct.unpack_from('<8I', b, 18)
    keys, o = [], ko
    for _ in range(nk):
        n, o = read_varint(b, o)
        keys.append(b[o:o + n].decode('utf-8', 'replace'))
        o += n
    classes, o = [], co
    for _ in range(nc):
        n, o = read_varint(b, o)
        extra, o = read_varint(b, o)
        fallbacks = list(struct.unpack_from('<%di' % extra, b, o)) if extra else []
        o += 4 * extra
        classes.append({'name': b[o:o + n].rstrip(b'\0').decode('utf-8', 'replace'), 'fallbacks': fallbacks})
        o += n
    values, o = [], vo
    for _ in range(nv):
        k, o = read_varint(b, o)
        t = b[o]
        o += 1
        if t == 0: v = struct.unpack_from('<b', b, o)[0]; o += 1
        elif t == 1: v = struct.unpack_from('<h', b, o)[0]; o += 2
        elif t == 2: v = struct.unpack_from('<i', b, o)[0]; o += 4
        elif t == 3: v = struct.unpack_from('<q', b, o)[0]; o += 8
        elif t == 4: v = True
        elif t == 5: v = False
        elif t == 6: v = struct.unpack_from('<f', b, o)[0]; o += 4
        elif t == 7: v = struct.unpack_from('<d', b, o)[0]; o += 8
        elif t == 8:
            n, o = read_varint(b, o)
            v = bytes(b[o:o + n]); o += n
        elif t == 9: v = None
        elif t == 10: v = ('ref', struct.unpack_from('<I', b, o)[0]); o += 4
        else: raise ValueError('unknown value type %d at %d' % (t, o - 1))
        values.append((k, t, v))
    objects, o = [], oo
    for _ in range(no):
        c, o = read_varint(b, o)
        f, o = read_varint(b, o)
        n, o = read_varint(b, o)
        objects.append((c, f, n))
    return {'format': fmt, 'coder': coder, 'keys': keys, 'classes': classes, 'values': values,
            'objects': objects, 'offsets': dict(objects=oo, keys=ko, values=vo, classes=co)}


def show(v):
    k, t, x = v
    if t == 10: return {'ref': x[1]}
    if t == 8:
        try:
            s = x.decode('utf-8')
            if s.isprintable(): return {'data': s}
        except UnicodeDecodeError:
            pass
        return {'data_hex': x[:32].hex() + ('...' if len(x) > 32 else '')}
    return x


def dump(path, mx):
    a = parse(open(path, 'rb').read())
    out = {'format': a['format'], 'coder_version': a['coder'], 'counts': {k: len(a[k]) for k in ('objects', 'keys', 'values', 'classes')},
           'offsets': a['offsets'], 'classes': [c['name'] for c in a['classes']], 'objects': []}
    for i, (c, f, n) in enumerate(a['objects'][:mx]):
        out['objects'].append({'index': i, 'class': a['classes'][c]['name'],
                               'values': [[a['keys'][a['values'][j][0]], a['values'][j][1], show(a['values'][j])] for j in range(f, f + n)]})
    print(json.dumps(out, indent=1))


def stats(paths):
    for p in paths:
        try:
            a = parse(open(p, 'rb').read())
            types = {}
            for _k, t, _v in a['values']: types[t] = types.get(t, 0) + 1
            print(f"{p}: format {a['format']} coder {a['coder']} objects {len(a['objects'])} keys {len(a['keys'])} "
                  f"values {len(a['values'])} classes {len(a['classes'])} value-types {dict(sorted(types.items()))}")
        except Exception as e:  # noqa: BLE001 - report and continue
            print(f'{p}: {e}')


def encode(graph_path, out_path):
    g = json.load(open(graph_path))
    classes = list(g.get('classes', []))
    objects = [dict(o) for o in g['objects']]

    def cls(name):
        if name not in classes: classes.append(name)
        return classes.index(name)
    keys, flat, objrecs = [], [], []

    def key(k):
        if k not in keys: keys.append(k)
        return keys.index(k)
    i = 0
    while i < len(objects):  # objects may grow (string sugar)
        o = objects[i]
        first = len(flat)
        for k, t, v in o.get('values', []):
            if t == 'string':
                objects.append({'class': 'NSString', 'values': [['NS.bytes', 'data', 'utf8:' + v]]})
                t, v = 'ref', len(objects) - 1
            flat.append((key(k), t, v))
        objrecs.append((cls(o['class']), first, len(flat) - first))
        i += 1
    vb = bytearray()
    for k, t, v in flat:
        vb += write_varint(k)
        if t == 'int':
            if -128 <= v < 128: vb += bytes([0]) + struct.pack('<b', v)
            elif -32768 <= v < 32768: vb += bytes([1]) + struct.pack('<h', v)
            elif -2**31 <= v < 2**31: vb += bytes([2]) + struct.pack('<i', v)
            else: vb += bytes([3]) + struct.pack('<q', v)
        elif t == 'bool': vb += bytes([4 if v else 5])
        elif t == 'float': vb += bytes([6]) + struct.pack('<f', v)
        elif t == 'double': vb += bytes([7]) + struct.pack('<d', v)
        elif t == 'data':
            d = v[5:].encode() if isinstance(v, str) and v.startswith('utf8:') else bytes.fromhex(v)
            vb += bytes([8]) + write_varint(len(d)) + d
        elif t == 'nil': vb += bytes([9])
        elif t == 'ref': vb += bytes([10]) + struct.pack('<I', v)
        else: raise ValueError('bad type ' + t)
    ob = b''.join(write_varint(c) + write_varint(f) + write_varint(n) for c, f, n in objrecs)
    kb = b''.join(write_varint(len(k.encode())) + k.encode() for k in keys)
    cb = b''.join(write_varint(len(c.encode()) + 1) + write_varint(0) + c.encode() + b'\0' for c in classes)
    hdr = 10 + 8 + 32
    oo = hdr; ko = oo + len(ob); vo = ko + len(kb); co = vo + len(vb)
    out = MAGIC + struct.pack('<ii', 1, 10) + struct.pack('<8I', len(objrecs), oo, len(keys), ko, len(flat), vo, len(classes), co) + ob + kb + vb + cb
    open(out_path, 'wb').write(out)
    print(f'{out_path}: {len(objrecs)} objects, {len(keys)} keys, {len(flat)} values, {len(classes)} classes, {len(out)} bytes')


if __name__ == '__main__':
    a = sys.argv[1:]
    if len(a) >= 2 and a[0] == 'dump':
        dump(a[1], int(a[a.index('--max') + 1]) if '--max' in a else 10**9)
    elif len(a) >= 2 and a[0] == 'stats':
        stats(a[1:])
    elif len(a) == 3 and a[0] == 'encode':
        encode(a[1], a[2])
    else:
        print(__doc__)
        sys.exit(1)
