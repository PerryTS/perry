
; Memory in a debug build. Freed memory is never used again, so an old address
; always leads to what it once was. Blocks lie in chunks, in the order they were
; made and with a gap after each; both lists are sorted, which finds the block
; of an address. Site 0 is "nowhere".
;
; Any number of threads use this memory at once: `perry.lock` is taken around
; every look at the lists and every change of them, and only the thread that
; set `perry.is_stopped` says anything.

; Start and bytes; the sites that made and freed it; for an arena the last block
; made in it; for such a block the one made before it, and the arena; 1 for a
; thread. A thread is a block that holds what the system calls it: its sites
; are where it started and where it was joined.
%block = type { i64, i64, i32, i32, i32, i32, i32, i32 }
; Start, end and first block.
%chunk = type { i64, i64, i32, i32 }

@perry.blocks = internal global ptr null
@perry.capacity = internal global i32 0
@perry.count = internal global i32 1
@perry.chunks = internal global [64 x %chunk] zeroinitializer
@perry.chunk_count = internal global i32 0
@perry.next = internal global i64 0
@perry.lock = internal global i32 0
@perry.is_stopped = internal global i32 0

declare ptr @realloc(ptr, i64) #1
declare i32 @atexit(ptr) #1
declare void @exit(i32) #1
declare i32 @dprintf(i32, ptr, ...) #1
declare i32 @sched_yield() #1

; A thread that finds the lock taken lets another thread run, so the one that
; has it goes on even where there are more threads than processors.
define internal void @perry.take_lock() #0 {
  br label %try
try:
  %old = cmpxchg ptr @perry.lock, i32 0, i32 1 acquire monotonic
  %is_taken = extractvalue { i32, i1 } %old, 1
  br i1 %is_taken, label %done, label %wait
wait:
  %yielded = call i32 @sched_yield()
  br label %try
done:
  ret void
}

define internal void @perry.drop_lock() #0 {
  store atomic i32 0, ptr @perry.lock release, align 4
  ret void
}

define internal ptr @perry.block_at(i32 %index) #0 {
  %blocks = load ptr, ptr @perry.blocks
  %wide = zext i32 %index to i64
  %block = getelementptr inbounds %block, ptr %blocks, i64 %wide
  ret ptr %block
}

define internal ptr @perry.site_name(i32 %site) #0 {
  %wide = zext i32 %site to i64
  %at = getelementptr inbounds ptr, ptr @perry.sites, i64 %wide
  %name = load ptr, ptr %at
  ret ptr %name
}

define internal void @perry.say_site(ptr %text, i32 %site) #0 {
  %is_known = icmp ne i32 %site, 0
  br i1 %is_known, label %say, label %done
say:
  %name = call ptr @perry.site_name(i32 %site)
  %said = call i32 (i32, ptr, ...) @dprintf(i32 2, ptr %text, ptr %name)
  br label %done
done:
  ret void
}

; Returns in one thread only, the first that asks: what a thread says is one
; text, and the program ends once. Every other thread waits here until then.
define internal void @perry.begin_report() #0 {
  br label %try
try:
  %old = cmpxchg ptr @perry.is_stopped, i32 0, i32 1 seq_cst seq_cst
  %is_first = extractvalue { i32, i1 } %old, 1
  br i1 %is_first, label %done, label %wait
wait:
  %yielded = call i32 @sched_yield()
  br label %try
done:
  ret void
}

define internal void @perry.stop(i32 %site, i32 %made, i32 %freed) #0 noinline cold noreturn {
  call void @perry.say_site(ptr @perry.says_at, i32 %site)
  call void @perry.say_site(ptr @perry.says_made, i32 %made)
  call void @perry.say_site(ptr @perry.says_freed_at, i32 %freed)
  call void @exit(i32 1)
  unreachable
}

define internal void @perry.stop_for(ptr %text, i32 %site, i32 %made, i32 %freed) #0 noinline cold noreturn {
  call void @perry.begin_report()
  %said = call i32 (i32, ptr, ...) @dprintf(i32 2, ptr %text)
  call void @perry.stop(i32 %site, i32 %made, i32 %freed)
  unreachable
}

; The same for a thread: where it started and where it was joined.
define internal void @perry.stop_for_thread(ptr %text, i32 %site, i32 %started, i32 %joined) #0 noinline cold noreturn {
  call void @perry.begin_report()
  %said = call i32 (i32, ptr, ...) @dprintf(i32 2, ptr %text)
  call void @perry.say_site(ptr @perry.says_at, i32 %site)
  call void @perry.say_site(ptr @perry.says_started, i32 %started)
  call void @perry.say_site(ptr @perry.says_joined_at, i32 %joined)
  call void @exit(i32 1)
  unreachable
}

define internal void @perry.stop_for_index(double %index, double %length, i32 %site) #0 noinline cold noreturn {
  call void @perry.begin_report()
  %said = call i32 (i32, ptr, ...) @dprintf(i32 2, ptr @perry.says_index, double %index, double %length)
  call void @perry.stop(i32 %site, i32 0, i32 0)
  unreachable
}

define internal void @perry.stop_for_value(double %value, ptr %type, i32 %site) #0 noinline cold noreturn {
  call void @perry.begin_report()
  %said = call i32 (i32, ptr, ...) @dprintf(i32 2, ptr @perry.says_fits, double %value, ptr %type)
  call void @perry.stop(i32 %site, i32 0, i32 0)
  unreachable
}

; The block that starts last before an address in a chunk, or 0.
define internal i32 @perry.find_block(i64 %address) #0 {
  %chunk_count = load i32, ptr @perry.chunk_count
  %all = load i32, ptr @perry.count
  br label %chunk_test
chunk_test:
  %c = phi i32 [ 0, %0 ], [ %c_next, %chunk_step ]
  %has_chunk = icmp ult i32 %c, %chunk_count
  br i1 %has_chunk, label %chunk_body, label %none
chunk_body:
  %chunk = getelementptr inbounds [64 x %chunk], ptr @perry.chunks, i32 0, i32 %c
  %start = load i64, ptr %chunk
  %end_at = getelementptr inbounds %chunk, ptr %chunk, i32 0, i32 1
  %end = load i64, ptr %end_at
  %is_after = icmp uge i64 %address, %start
  %is_before = icmp ult i64 %address, %end
  %is_here = and i1 %is_after, %is_before
  br i1 %is_here, label %here, label %chunk_step
chunk_step:
  %c_next = add i32 %c, 1
  br label %chunk_test
here:
  %first_at = getelementptr inbounds %chunk, ptr %chunk, i32 0, i32 2
  %first = load i32, ptr %first_at
  %c_after = add i32 %c, 1
  %has_after = icmp ult i32 %c_after, %chunk_count
  br i1 %has_after, label %inner, label %search
inner:
  %after = getelementptr inbounds [64 x %chunk], ptr @perry.chunks, i32 0, i32 %c_after
  %after_first_at = getelementptr inbounds %chunk, ptr %after, i32 0, i32 2
  %after_first = load i32, ptr %after_first_at
  br label %search
search:
  %limit = phi i32 [ %all, %here ], [ %after_first, %inner ]
  br label %search_test
search_test:
  ; `low` starts at or before the address, `high` after it.
  %low = phi i32 [ %first, %search ], [ %low_next, %search_body ]
  %high = phi i32 [ %limit, %search ], [ %high_next, %search_body ]
  %between = sub i32 %high, %low
  %is_open = icmp ugt i32 %between, 1
  br i1 %is_open, label %search_body, label %found
search_body:
  %half = lshr i32 %between, 1
  %middle = add i32 %low, %half
  %middle_at = call ptr @perry.block_at(i32 %middle)
  %middle_start = load i64, ptr %middle_at
  %is_low = icmp ule i64 %middle_start, %address
  %low_next = select i1 %is_low, i32 %middle, i32 %low
  %high_next = select i1 %is_low, i32 %high, i32 %middle
  br label %search_test
found:
  ret i32 %low
none:
  ret i32 0
}

; A new block; `arena` is the block of its arena, or 0, and `kind` is 1 for a
; thread.
define internal ptr @perry.make_block(i64 %bytes, i32 %arena, i32 %kind, i32 %site) #0 {
  call void @perry.take_lock()
  %index = load i32, ptr @perry.count
  %is_first = icmp eq i32 %index, 1
  br i1 %is_first, label %watch, label %place
watch:
  %watched = call i32 @atexit(ptr @perry.report_leaks)
  br label %place
place:
  %padded = add i64 %bytes, 31
  %room = and i64 %padded, -16
  %next = load i64, ptr @perry.next
  %after = add i64 %next, %room
  %chunk_count = load i32, ptr @perry.chunk_count
  %has_chunk = icmp ne i32 %chunk_count, 0
  br i1 %has_chunk, label %current, label %grow
current:
  %last_chunk = sub i32 %chunk_count, 1
  %last_at = getelementptr inbounds [64 x %chunk], ptr @perry.chunks, i32 0, i32 %last_chunk, i32 1
  %last_end = load i64, ptr %last_at
  %has_room = icmp ule i64 %after, %last_end
  br i1 %has_room, label %record, label %grow
grow:
  ; Each chunk is twice the one before, so there are never many.
  %shift = zext i32 %chunk_count to i64
  %usual = shl i64 1048576, %shift
  %is_large = icmp ugt i64 %room, %usual
  %size = select i1 %is_large, i64 %room, i64 %usual
  %memory = call ptr @calloc(i64 1, i64 %size)
  %has_memory = icmp ne ptr %memory, null
  br i1 %has_memory, label %add_chunk, label %full
full:
  call void @perry.stop_for(ptr @perry.says_full, i32 %site, i32 0, i32 0)
  unreachable
add_chunk:
  %start = ptrtoint ptr %memory to i64
  %end = add i64 %start, %size
  %new_at = getelementptr inbounds [64 x %chunk], ptr @perry.chunks, i32 0, i32 %chunk_count
  store i64 %start, ptr %new_at
  %new_end_at = getelementptr inbounds %chunk, ptr %new_at, i32 0, i32 1
  store i64 %end, ptr %new_end_at
  %new_first_at = getelementptr inbounds %chunk, ptr %new_at, i32 0, i32 2
  store i32 %index, ptr %new_first_at
  %more_chunks = add i32 %chunk_count, 1
  store i32 %more_chunks, ptr @perry.chunk_count
  %grown_after = add i64 %start, %room
  br label %record
record:
  %address = phi i64 [ %next, %current ], [ %start, %add_chunk ]
  %new_next = phi i64 [ %after, %current ], [ %grown_after, %add_chunk ]
  store i64 %new_next, ptr @perry.next
  %capacity = load i32, ptr @perry.capacity
  %has_place = icmp ult i32 %index, %capacity
  br i1 %has_place, label %write, label %extend
extend:
  %doubled = mul i32 %capacity, 2
  %more = add i32 %doubled, 1024
  %wide = zext i32 %more to i64
  %record_bytes = mul i64 %wide, 40
  %old_blocks = load ptr, ptr @perry.blocks
  %new_blocks = call ptr @realloc(ptr %old_blocks, i64 %record_bytes)
  store ptr %new_blocks, ptr @perry.blocks
  store i32 %more, ptr @perry.capacity
  br label %write
write:
  %block = call ptr @perry.block_at(i32 %index)
  %b0 = insertvalue %block zeroinitializer, i64 %address, 0
  %b1 = insertvalue %block %b0, i64 %bytes, 1
  %b2 = insertvalue %block %b1, i32 %site, 2
  %b3 = insertvalue %block %b2, i32 %arena, 6
  %b4 = insertvalue %block %b3, i32 %kind, 7
  store %block %b4, ptr %block
  %new_count = add i32 %index, 1
  store i32 %new_count, ptr @perry.count
  %is_inside = icmp ne i32 %arena, 0
  br i1 %is_inside, label %link, label %done
link:
  %arena_block = call ptr @perry.block_at(i32 %arena)
  %newest_at = getelementptr inbounds %block, ptr %arena_block, i32 0, i32 4
  %newest = load i32, ptr %newest_at
  %before_at = getelementptr inbounds %block, ptr %block, i32 0, i32 5
  store i32 %newest, ptr %before_at
  store i32 %index, ptr %newest_at
  br label %done
done:
  call void @perry.drop_lock()
  %result = inttoptr i64 %address to ptr
  ret ptr %result
}

define internal ptr @perry.debug_allocate(i64 %count, i64 %size, i32 %site) #0 {
  %bytes = mul i64 %count, %size
  %memory = call ptr @perry.make_block(i64 %bytes, i32 0, i32 0, i32 %site)
  ret ptr %memory
}

define internal ptr @perry.debug_arena(i64 %size, i32 %site) #0 {
  %arena = call ptr @perry.make_block(i64 32, i32 0, i32 0, i32 %site)
  %size_at = getelementptr inbounds i8, ptr %arena, i64 24
  %low = trunc i64 %size to i32
  store i32 %low, ptr %size_at
  ret ptr %arena
}

define internal ptr @perry.debug_arena_allocate(ptr %arena, i64 %bytes, i64 %align, i32 %site) #0 {
  %checked = call ptr @perry.debug_check(ptr %arena, i64 32, i32 %site)
  %address = ptrtoint ptr %arena to i64
  call void @perry.take_lock()
  %index = call i32 @perry.find_block(i64 %address)
  call void @perry.drop_lock()
  %memory = call ptr @perry.make_block(i64 %bytes, i32 %index, i32 0, i32 %site)
  ret ptr %memory
}

; The address, once it is known that `bytes` from there can be used. Memory of
; the caller, such as that of its typed arrays, is in no chunk.
define internal ptr @perry.debug_check(ptr %memory, i64 %bytes, i32 %site) #0 {
  %is_null = icmp eq ptr %memory, null
  br i1 %is_null, label %null, label %look
null:
  %is_empty = icmp eq i64 %bytes, 0
  br i1 %is_empty, label %fine, label %null_used
null_used:
  call void @perry.stop_for(ptr @perry.says_null, i32 %site, i32 0, i32 0)
  unreachable
look:
  %address = ptrtoint ptr %memory to i64
  call void @perry.take_lock()
  %index = call i32 @perry.find_block(i64 %address)
  %is_ours = icmp ne i32 %index, 0
  br i1 %is_ours, label %read, label %other
other:
  call void @perry.drop_lock()
  br label %fine
read:
  %at = call ptr @perry.block_at(i32 %index)
  %block = load %block, ptr %at
  call void @perry.drop_lock()
  %start = extractvalue %block %block, 0
  %size = extractvalue %block %block, 1
  %made = extractvalue %block %block, 2
  %freed = extractvalue %block %block, 3
  %offset = sub i64 %address, %start
  %used = add i64 %offset, %bytes
  %is_inside = icmp ule i64 %used, %size
  br i1 %is_inside, label %inside, label %outside
outside:
  call void @perry.stop_for(ptr @perry.says_outside, i32 %site, i32 %made, i32 %freed)
  unreachable
inside:
  %is_live = icmp eq i32 %freed, 0
  br i1 %is_live, label %fine, label %dead
dead:
  call void @perry.stop_for(ptr @perry.says_freed, i32 %site, i32 %made, i32 %freed)
  unreachable
fine:
  ret ptr %memory
}

define internal void @perry.debug_free(ptr %memory, i32 %site) #0 {
  %is_null = icmp eq ptr %memory, null
  br i1 %is_null, label %done, label %look
look:
  %address = ptrtoint ptr %memory to i64
  call void @perry.take_lock()
  %index = call i32 @perry.find_block(i64 %address)
  %is_ours = icmp ne i32 %index, 0
  br i1 %is_ours, label %read, label %unknown
unknown:
  call void @perry.drop_lock()
  call void @perry.stop_for(ptr @perry.says_inside, i32 %site, i32 0, i32 0)
  unreachable
read:
  %at = call ptr @perry.block_at(i32 %index)
  %block = load %block, ptr %at
  %start = extractvalue %block %block, 0
  %made = extractvalue %block %block, 2
  %freed = extractvalue %block %block, 3
  %newest = extractvalue %block %block, 4
  %arena = extractvalue %block %block, 6
  %is_live = icmp eq i32 %freed, 0
  br i1 %is_live, label %live, label %twice
twice:
  call void @perry.drop_lock()
  call void @perry.stop_for(ptr @perry.says_twice, i32 %site, i32 %made, i32 %freed)
  unreachable
live:
  %is_start = icmp eq i64 %start, %address
  br i1 %is_start, label %whole, label %part
part:
  call void @perry.drop_lock()
  call void @perry.stop_for(ptr @perry.says_inside, i32 %site, i32 %made, i32 0)
  unreachable
whole:
  %is_own = icmp eq i32 %arena, 0
  br i1 %is_own, label %release, label %belongs
belongs:
  call void @perry.drop_lock()
  call void @perry.stop_for(ptr @perry.says_arena, i32 %site, i32 %made, i32 0)
  unreachable
release:
  %freed_at = getelementptr inbounds %block, ptr %at, i32 0, i32 3
  store i32 %site, ptr %freed_at
  br label %test
test:
  %member = phi i32 [ %newest, %release ], [ %before, %body ]
  %has_member = icmp ne i32 %member, 0
  br i1 %has_member, label %body, label %end
body:
  %member_at = call ptr @perry.block_at(i32 %member)
  %member_freed_at = getelementptr inbounds %block, ptr %member_at, i32 0, i32 3
  store i32 %site, ptr %member_freed_at
  %before_at = getelementptr inbounds %block, ptr %member_at, i32 0, i32 5
  %before = load i32, ptr %before_at
  br label %test
end:
  call void @perry.drop_lock()
  br label %done
done:
  ret void
}

; A thread that starts: what the system calls it is kept in a block, and the
; program gets the address of the block. A block is never used again, so a
; thread that was joined is known for as long as the program runs.
define internal ptr @perry.debug_thread(ptr %handle, i32 %site) #0 {
  %thread = call ptr @perry.make_block(i64 8, i32 0, i32 1, i32 %site)
  store ptr %handle, ptr %thread
  ret ptr %thread
}

; What the system calls a thread that is joined now, for the first time.
define internal ptr @perry.debug_join(ptr %thread, i32 %site) #0 {
  %is_null = icmp eq ptr %thread, null
  br i1 %is_null, label %null, label %look
null:
  call void @perry.stop_for_thread(ptr @perry.says_join_null, i32 %site, i32 0, i32 0)
  unreachable
look:
  %address = ptrtoint ptr %thread to i64
  call void @perry.take_lock()
  %index = call i32 @perry.find_block(i64 %address)
  %is_ours = icmp ne i32 %index, 0
  br i1 %is_ours, label %read, label %unknown
read:
  %at = call ptr @perry.block_at(i32 %index)
  %block = load %block, ptr %at
  %start = extractvalue %block %block, 0
  %started = extractvalue %block %block, 2
  %joined = extractvalue %block %block, 3
  %kind = extractvalue %block %block, 7
  %is_start = icmp eq i64 %start, %address
  %is_thread = icmp eq i32 %kind, 1
  %is_known = and i1 %is_start, %is_thread
  br i1 %is_known, label %known, label %unknown
unknown:
  call void @perry.drop_lock()
  call void @perry.stop_for_thread(ptr @perry.says_no_thread, i32 %site, i32 0, i32 0)
  unreachable
known:
  %is_running = icmp eq i32 %joined, 0
  br i1 %is_running, label %first, label %twice
twice:
  call void @perry.drop_lock()
  call void @perry.stop_for_thread(ptr @perry.says_joined, i32 %site, i32 %started, i32 %joined)
  unreachable
first:
  ; Before the system is asked: of two threads that join it, one comes here.
  %joined_at = getelementptr inbounds %block, ptr %at, i32 0, i32 3
  store i32 %site, ptr %joined_at
  call void @perry.drop_lock()
  %handle = load ptr, ptr %thread
  ret ptr %handle
}

; Says for each site how much of what it made was never freed, and how many
; threads it started that were never joined.
define internal void @perry.report_leaks() #0 {
  %old = cmpxchg ptr @perry.is_stopped, i32 0, i32 1 seq_cst seq_cst
  %is_first = extractvalue { i32, i1 } %old, 1
  br i1 %is_first, label %start, label %done
start:
  %site_count = load i32, ptr @perry.site_count
  %wide_count = zext i32 %site_count to i64
  %sums = call ptr @calloc(i64 %wide_count, i64 24)
  ; Threads that were never joined may still run.
  call void @perry.take_lock()
  %all = load i32, ptr @perry.count
  br label %test
test:
  %index = phi i32 [ 1, %start ], [ %index_next, %step ]
  %has_block = icmp ult i32 %index, %all
  br i1 %has_block, label %body, label %counted
body:
  %at = call ptr @perry.block_at(i32 %index)
  %block = load %block, ptr %at
  %size = extractvalue %block %block, 1
  %made = extractvalue %block %block, 2
  %freed = extractvalue %block %block, 3
  %arena = extractvalue %block %block, 6
  %kind = extractvalue %block %block, 7
  %freed_or_member = or i32 %freed, %arena
  %is_leak = icmp eq i32 %freed_or_member, 0
  br i1 %is_leak, label %add, label %step
add:
  %wide_made = zext i32 %made to i64
  %sum_at = getelementptr inbounds { i64, i64, i64 }, ptr %sums, i64 %wide_made
  %is_thread = icmp eq i32 %kind, 1
  br i1 %is_thread, label %add_thread, label %add_memory
add_thread:
  %threads_at = getelementptr inbounds { i64, i64, i64 }, ptr %sum_at, i32 0, i32 2
  %threads = load i64, ptr %threads_at
  %more_threads = add i64 %threads, 1
  store i64 %more_threads, ptr %threads_at
  br label %step
add_memory:
  %sum = load i64, ptr %sum_at
  %more = add i64 %sum, 1
  store i64 %more, ptr %sum_at
  %bytes_at = getelementptr inbounds { i64, i64, i64 }, ptr %sum_at, i32 0, i32 1
  %bytes = load i64, ptr %bytes_at
  %more_bytes = add i64 %bytes, %size
  store i64 %more_bytes, ptr %bytes_at
  br label %step
step:
  %index_next = add i32 %index, 1
  br label %test
counted:
  call void @perry.drop_lock()
  br label %say_test
say_test:
  %site = phi i32 [ 0, %counted ], [ %site_next, %say_step ]
  %has_site = icmp ult i32 %site, %site_count
  br i1 %has_site, label %say_body, label %done
say_body:
  %wide_site = zext i32 %site to i64
  %total_at = getelementptr inbounds { i64, i64, i64 }, ptr %sums, i64 %wide_site
  %total = load { i64, i64, i64 }, ptr %total_at
  %blocks = extractvalue { i64, i64, i64 } %total, 0
  %total_bytes = extractvalue { i64, i64, i64 } %total, 1
  %total_threads = extractvalue { i64, i64, i64 } %total, 2
  %name = call ptr @perry.site_name(i32 %site)
  %is_any = icmp ne i64 %blocks, 0
  br i1 %is_any, label %say, label %say_threads
say:
  %said = call i32 (i32, ptr, ...) @dprintf(i32 2, ptr @perry.says_leak, i64 %total_bytes, i64 %blocks, ptr %name)
  br label %say_threads
say_threads:
  %is_any_thread = icmp ne i64 %total_threads, 0
  br i1 %is_any_thread, label %say_thread, label %say_step
say_thread:
  %said_thread = call i32 (i32, ptr, ...) @dprintf(i32 2, ptr @perry.says_threads, i64 %total_threads, ptr %name)
  br label %say_step
say_step:
  %site_next = add i32 %site, 1
  br label %say_test
done:
  ret void
}
