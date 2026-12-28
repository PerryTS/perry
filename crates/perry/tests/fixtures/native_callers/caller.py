# Calls every function of `calc.ts` with ctypes. The types below are written
# by hand from `calc.h`; the header is read for its constants, which are not in
# the library, and for the layout it promises.
# usage: caller.py <library> <header> one|threads <rounds> <adds>
import ctypes
import re
import struct
import sys
import threading
import time
from ctypes import (
    POINTER, Structure, c_bool, c_double, c_float, c_int8, c_int16, c_int32, c_int64, c_uint8,
    c_uint16, c_uint32, c_uint64,
)

THREADS = 16
NAMES = (
    "addU8:u addU16:u addU32:u subI8:i subI16:i subI32:i mulU64:u squareU64:u subI64:i lowI64:i "
    "scaleF32:f distance:f negateTrue:u negateFalse:u isOdd:u limit:u LIMIT:u MASK:u HALF:f "
    "rowC:u rowD:u rowSum3:f rowA:u rowB:u rowC2:u rowD2:u rowE:i rowF:i rowG:i rowH:i rowI:f "
    "rowJ:f rowOk:u rowSum:f rowWide:u rowLow:i stackSize:u stackSum:f stackTop:i stackNext:i "
    "pop1:i pop2:i stackSum2:f sizeNull:u size:u square0:u square63:u bytesSum:u byte0:u "
    "byte255:u pointsMove:f pointX:f pointY:f pointId:u added:u seriesCount:u seriesRoom:u "
    "seriesLast:u seriesTotal:f"
)


class Point(Structure):
    _fields_ = [("x", c_double), ("y", c_double), ("id", c_uint32)]


class Item(Structure):
    pass


Item._fields_ = [("value", c_int32), ("next", POINTER(Item))]


class Stack(Structure):
    _fields_ = [("top", POINTER(Item)), ("size", c_uint32)]


class Row(Structure):
    _fields_ = [
        ("a", c_uint8), ("b", c_uint16), ("c", c_uint32), ("d", c_uint64),
        ("e", c_int8), ("f", c_int16), ("g", c_int32), ("h", c_int64),
        ("i", c_float), ("j", c_double), ("ok", c_bool),
    ]


class ArrayU32(Structure):
    _fields_ = [("data", POINTER(c_uint32)), ("length", c_uint32)]


class Series(Structure):
    _fields_ = [("values", ArrayU32), ("count", c_uint32)]


STRUCTS = {
    "Point": Point, "Item": Item, "Stack": Stack, "Row": Row, "Series": Series,
    "perry_array_u32": ArrayU32,
}
with open(sys.argv[2]) as file:
    header = file.read()

# The header says where every field is; ctypes must put it there too.
checked = 0
for name, size in re.findall(r"PERRY_LAYOUT\(sizeof\(struct (\w+)\) == (\d+)\);", header):
    assert ctypes.sizeof(STRUCTS[name]) == int(size), name
    checked += 1
for name, field, offset in re.findall(
    r"PERRY_LAYOUT\(offsetof\(struct (\w+), (\w+)\) == (\d+)\);", header
):
    assert getattr(STRUCTS[name], field).offset == int(offset), (name, field)
    checked += 1
assert checked == 6 + sum(len(s._fields_) for s in STRUCTS.values()), checked


def constant(name):
    text = re.search(r"^#define %s (.*)$" % name, header, re.M).group(1)
    wide = re.fullmatch(r"U?INT64_C\((\d+)\)", text)
    return int(wide.group(1)) if wide else float(text) if "." in text else int(text)


LIMIT, MASK, HALF = constant("LIMIT"), constant("MASK"), constant("HALF")

calc = ctypes.CDLL(sys.argv[1])


def declare(name, result, *arguments):
    function = getattr(calc, name)
    function.restype = result
    function.argtypes = arguments
    return function


addU8 = declare("addU8", c_uint8, c_uint8, c_uint8)
addU16 = declare("addU16", c_uint16, c_uint16, c_uint16)
addU32 = declare("addU32", c_uint32, c_uint32, c_uint32)
subI8 = declare("subI8", c_int8, c_int8, c_int8)
subI16 = declare("subI16", c_int16, c_int16, c_int16)
subI32 = declare("subI32", c_int32, c_int32, c_int32)
mulU64 = declare("mulU64", c_uint64, c_uint64, c_uint64)
subI64 = declare("subI64", c_int64, c_int64, c_int64)
scaleF32 = declare("scaleF32", c_float, c_float, c_float)
distance = declare("distance", c_double, c_double, c_double)
negate = declare("negate", c_bool, c_bool)
isOdd = declare("isOdd", c_bool, c_uint32)
limit = declare("limit", c_uint32)
rowNew = declare("rowNew", POINTER(Row), c_uint32)
rowStep = declare("rowStep", None, POINTER(Row))
rowSum = declare("rowSum", c_double, POINTER(Row))
rowWide = declare("rowWide", c_uint64, POINTER(Row))
rowLow = declare("rowLow", c_int64, POINTER(Row))
rowFree = declare("rowFree", None, POINTER(Row))
stackNew = declare("stackNew", POINTER(Stack))
stackPush = declare("stackPush", None, POINTER(Stack), c_int32)
stackPop = declare("stackPop", c_int32, POINTER(Stack))
stackSum = declare("stackSum", c_double, POINTER(Stack))
stackSize = declare("stackSize", c_uint32, POINTER(Stack))
stackFree = declare("stackFree", None, POINTER(Stack))
fillSquares = declare("fillSquares", None, POINTER(c_uint32), c_uint32, c_uint32)
fillBytes = declare("fillBytes", c_uint32, POINTER(c_uint8), c_uint32, c_uint32)
pointsMove = declare("pointsMove", c_double, POINTER(Point), c_uint32, c_double)
seriesNew = declare("seriesNew", POINTER(Series), c_uint32)
seriesAdd = declare("seriesAdd", c_bool, POINTER(Series), c_uint32)
seriesTotal = declare("seriesTotal", c_double, POINTER(Series))
seriesFree = declare("seriesFree", None, POINTER(Series))
countAdd = declare("countAdd", c_uint32, c_uint32)
countRead = declare("countRead", c_uint32)

BITS = (1 << 64) - 1


def f(x):
    return struct.unpack("<Q", struct.pack("<d", x))[0]


def i(x):
    return x & BITS


def work(s):
    """What one round of calls returns, as 64-bit patterns."""
    r = [
        addU8(200, 100 + s), addU16(65535, 2 + s), addU32(4294967295, 7 + s),
        i(subI8(-128, 1 + s)), i(subI16(-32768, 1 + s)), i(subI32(-2147483648, 1 + s)),
        mulU64(BITS, 3 + s), mulU64(3000000019 + s, 3000000019),
        i(subI64(-9223372036854775807, 1)), i(subI64(5 + s, 9007199254740993)),
        f(scaleF32(c_float(0.1).value, 3 + s)), f(distance(3 + s, 4)),
        int(negate(True)), int(negate(False)), int(isOdd(7 + s)), limit(),
        LIMIT, MASK, f(HALF),
    ]

    row = rowNew(1000 + s)
    fields = row.contents
    r += [fields.c, fields.d]
    for _ in range(3):
        rowStep(row)
    r.append(f(rowSum(row)))
    fields.c = 4000000000 - s
    fields.e = -7
    fields.d = MASK - s
    fields.h = -9223372036854775808 + s
    fields.i = 2.5
    fields.j = -0.125
    fields.ok = False
    rowStep(row)
    r += [
        fields.a, fields.b, fields.c, fields.d, i(fields.e), i(fields.f), i(fields.g),
        i(fields.h), f(fields.i), f(fields.j), int(fields.ok),
        f(rowSum(row)), rowWide(row), i(rowLow(row)),
    ]
    rowFree(row)

    stack = stackNew()
    for k in range(100):
        stackPush(stack, k * 37 - 1000 + s)
    top = stack.contents.top.contents
    r += [stack.contents.size, f(stackSum(stack)), i(top.value), i(top.next.contents.value)]
    top.next.contents.value = -5
    r += [i(stackPop(stack)), i(stackPop(stack)), f(stackSum(stack)), stackSize(None), stackSize(stack)]
    stackFree(stack)

    squares = (c_uint32 * 64)()
    fillSquares(squares, 64, 65530 + s)
    r += [squares[0], squares[63]]
    data = (c_uint8 * 256)()
    r += [fillBytes(data, 256, 12345 + s), data[0], data[255]]
    points = (Point * 8)()
    for k in range(8):
        points[k].x, points[k].y, points[k].id = k, 2 * k + 0.5, 99
    r += [f(pointsMove(points, 8, 0.25 + s)), f(points[7].x), f(points[7].y), points[7].id]

    series = seriesNew(16)
    added = 0
    for k in range(20):
        if seriesAdd(series, 1000003 * k + s):
            added += 1
    values = series.contents.values
    r += [added, series.contents.count, values.length, values.data[15]]
    values.data[0] = 4294967295
    r.append(f(seriesTotal(series)))
    seriesFree(series)
    return r


mode, rounds, adds = sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
expected = [work(s) for s in range(THREADS)]
names = NAMES.split(" ")
assert len(names) == len(expected[0])
for name, value in zip(names, expected[0]):
    name, kind = name.split(":")
    if kind == "i" and value >= 1 << 63:
        value -= 1 << 64
    print(name, "%016x" % value if kind == "f" else value)
digest = 0xCBF29CE484222325
for results in expected:
    for value in results:
        digest = ((digest ^ value) * 0x100000001B3) & BITS
print("digest", digest)
print("countAdd", countAdd(5))
print("countAdd", countAdd(7))
print("countRead", countRead())
if mode == "one":
    sys.exit(0)

starts, ends, failed = [0] * THREADS, [0] * THREADS, [-1] * THREADS


def repeat(t):
    """Repeats the round of its seed until a result is not a single thread's."""
    starts[t] = time.monotonic_ns()
    for number in range(rounds):
        if work(t) != expected[t]:
            failed[t] = number
            break
    ends[t] = time.monotonic_ns()


lock = threading.Lock()


def add(by):
    for _ in range(adds):
        with lock:
            countAdd(by)


def on_all_threads(function, argument):
    threads = [threading.Thread(target=function, args=(argument(t),)) for t in range(THREADS)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()


on_all_threads(repeat, lambda t: t)
for t in range(THREADS):
    if failed[t] >= 0:
        print("thread", t, "differs in round", failed[t])
if max(failed) < 0:
    print("threads", THREADS, "agree")
on_all_threads(add, lambda t: t + 1)
print("shared", countRead())
print("together", (min(ends) - max(starts)) // 1000000)
