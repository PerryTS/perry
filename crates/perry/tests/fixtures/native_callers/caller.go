// Calls every function of `calc.ts` through cgo and the generated header.
// usage: caller one|threads <rounds> <adds>
package main

// #include "calc.h"
import "C"

import (
	"fmt"
	"math"
	"os"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"
	"unsafe"
)

const (
	slots   = 59
	threads = 16
	names   = "addU8:u addU16:u addU32:u subI8:i subI16:i subI32:i mulU64:u squareU64:u subI64:i lowI64:i " +
		"scaleF32:f distance:f negateTrue:u negateFalse:u isOdd:u limit:u LIMIT:u MASK:u HALF:f " +
		"rowC:u rowD:u rowSum3:f rowA:u rowB:u rowC2:u rowD2:u rowE:i rowF:i rowG:i rowH:i rowI:f " +
		"rowJ:f rowOk:u rowSum:f rowWide:u rowLow:i stackSize:u stackSum:f stackTop:i stackNext:i " +
		"pop1:i pop2:i stackSum2:f sizeNull:u size:u square0:u square63:u bytesSum:u byte0:u " +
		"byte255:u pointsMove:f pointX:f pointY:f pointId:u added:u seriesCount:u seriesRoom:u " +
		"seriesLast:u seriesTotal:f"
)

func f(x float64) uint64 { return math.Float64bits(x) }

func b(x C.bool) uint64 {
	if x {
		return 1
	}
	return 0
}

// What one round of calls returns, as 64-bit patterns. Every object and array
// of a round is its own.
func work(seed uint32) [slots]uint64 {
	var r [slots]uint64
	n := 0
	put := func(value uint64) {
		r[n] = value
		n++
	}
	s := C.uint32_t(seed)
	put(uint64(C.addU8(200, C.uint8_t(100+seed))))
	put(uint64(C.addU16(65535, C.uint16_t(2+seed))))
	put(uint64(C.addU32(4294967295, 7+s)))
	put(uint64(int64(C.subI8(-128, C.int8_t(1+seed)))))
	put(uint64(int64(C.subI16(-32768, C.int16_t(1+seed)))))
	put(uint64(int64(C.subI32(math.MinInt32, C.int32_t(1+seed)))))
	put(uint64(C.mulU64(math.MaxUint64, C.uint64_t(3+seed))))
	put(uint64(C.mulU64(C.uint64_t(3000000019+uint64(seed)), 3000000019)))
	put(uint64(C.subI64(-9223372036854775807, 1)))
	put(uint64(C.subI64(C.int64_t(5+seed), 9007199254740993)))
	put(f(float64(C.scaleF32(0.1, C.float(3+seed)))))
	put(f(float64(C.distance(C.double(3+seed), 4))))
	put(b(C.negate(true)))
	put(b(C.negate(false)))
	put(b(C.isOdd(7 + s)))
	put(uint64(C.limit()))
	put(uint64(C.LIMIT))
	put(uint64(C.MASK))
	put(f(C.HALF))

	row := C.rowNew(1000 + s)
	put(uint64(row.c))
	put(uint64(row.d))
	for k := 0; k < 3; k++ {
		C.rowStep(row)
	}
	put(f(float64(C.rowSum(row))))
	row.c = 4000000000 - s
	row.e = -7
	row.d = C.MASK - C.uint64_t(seed)
	row.h = math.MinInt64 + C.int64_t(seed)
	row.i = 2.5
	row.j = -0.125
	row.ok = false
	C.rowStep(row)
	put(uint64(row.a))
	put(uint64(row.b))
	put(uint64(row.c))
	put(uint64(row.d))
	put(uint64(int64(row.e)))
	put(uint64(int64(row.f)))
	put(uint64(int64(row.g)))
	put(uint64(row.h))
	put(f(float64(row.i)))
	put(f(float64(row.j)))
	put(b(row.ok))
	put(f(float64(C.rowSum(row))))
	put(uint64(C.rowWide(row)))
	put(uint64(C.rowLow(row)))
	C.rowFree(row)

	stack := C.stackNew()
	for k := 0; k < 100; k++ {
		C.stackPush(stack, C.int32_t(k*37-1000+int(seed)))
	}
	put(uint64(stack.size))
	put(f(float64(C.stackSum(stack))))
	put(uint64(int64(stack.top.value)))
	put(uint64(int64(stack.top.next.value)))
	stack.top.next.value = -5
	put(uint64(int64(C.stackPop(stack))))
	put(uint64(int64(C.stackPop(stack))))
	put(f(float64(C.stackSum(stack))))
	put(uint64(C.stackSize(nil)))
	put(uint64(C.stackSize(stack)))
	C.stackFree(stack)

	var squares [64]C.uint32_t
	C.fillSquares(&squares[0], 64, 65530+s)
	put(uint64(squares[0]))
	put(uint64(squares[63]))
	var bytes [256]C.uint8_t
	put(uint64(C.fillBytes(&bytes[0], 256, 12345+s)))
	put(uint64(bytes[0]))
	put(uint64(bytes[255]))
	var points [8]C.struct_Point
	for k := range points {
		points[k].x = C.double(k)
		points[k].y = C.double(2*k) + 0.5
		points[k].id = 99
	}
	put(f(float64(C.pointsMove(&points[0], 8, 0.25+C.double(seed)))))
	put(f(float64(points[7].x)))
	put(f(float64(points[7].y)))
	put(uint64(points[7].id))

	series := C.seriesNew(16)
	added := 0
	for k := uint32(0); k < 20; k++ {
		if C.seriesAdd(series, C.uint32_t(1000003*k+seed)) {
			added++
		}
	}
	put(uint64(added))
	put(uint64(series.count))
	put(uint64(series.values.length))
	values := unsafe.Slice(series.values.data, 16)
	put(uint64(values[15]))
	values[0] = 4294967295
	put(f(float64(C.seriesTotal(series))))
	C.seriesFree(series)
	if n != slots {
		panic("the number of results")
	}
	return r
}

// Runs a function on 16 goroutines, each on an operating system thread of
// its own.
func onAllThreads(run func(t int)) {
	var done sync.WaitGroup
	for t := 0; t < threads; t++ {
		done.Add(1)
		go func(t int) {
			defer done.Done()
			runtime.LockOSThread()
			defer runtime.UnlockOSThread()
			run(t)
		}(t)
	}
	done.Wait()
}

func main() {
	runtime.GOMAXPROCS(threads)
	mode := os.Args[1]
	rounds, _ := strconv.Atoi(os.Args[2])
	adds, _ := strconv.Atoi(os.Args[3])

	var expected [threads][slots]uint64
	for s := range expected {
		expected[s] = work(uint32(s))
	}
	for k, name := range strings.Split(names, " ") {
		name, kind, _ := strings.Cut(name, ":")
		switch value := expected[0][k]; kind {
		case "u":
			fmt.Printf("%s %d\n", name, value)
		case "i":
			fmt.Printf("%s %d\n", name, int64(value))
		default:
			fmt.Printf("%s %016x\n", name, value)
		}
	}
	digest := uint64(0xcbf29ce484222325)
	for s := range expected {
		for _, value := range expected[s] {
			digest = (digest ^ value) * 0x100000001b3
		}
	}
	fmt.Printf("digest %d\n", digest)
	fmt.Printf("countAdd %d\n", uint32(C.countAdd(5)))
	fmt.Printf("countAdd %d\n", uint32(C.countAdd(7)))
	fmt.Printf("countRead %d\n", uint32(C.countRead()))
	if mode == "one" {
		return
	}

	var starts, ends [threads]time.Time
	var failed [threads]int
	begin := time.Now()
	onAllThreads(func(t int) {
		// Repeats the round of its seed until a result is not a single thread's.
		failed[t] = -1
		starts[t] = time.Now()
		for round := 0; round < rounds; round++ {
			if work(uint32(t)) != expected[t] {
				failed[t] = round
				break
			}
		}
		ends[t] = time.Now()
	})
	lastStart, firstEnd := begin, time.Now()
	agree := true
	for t := 0; t < threads; t++ {
		if starts[t].After(lastStart) {
			lastStart = starts[t]
		}
		if ends[t].Before(firstEnd) {
			firstEnd = ends[t]
		}
		if failed[t] >= 0 {
			fmt.Printf("thread %d differs in round %d\n", t, failed[t])
			agree = false
		}
	}
	if agree {
		fmt.Printf("threads %d agree\n", threads)
	}
	var lock sync.Mutex
	onAllThreads(func(t int) {
		for k := 0; k < adds; k++ {
			lock.Lock()
			C.countAdd(C.uint32_t(t + 1))
			lock.Unlock()
		}
	})
	fmt.Printf("shared %d\n", uint32(C.countRead()))
	fmt.Printf("together %d\n", firstEnd.Sub(lastStart).Milliseconds())
}
