# Scalar kernel-target diagnostic

This measures the `u64` workload from [bbtree-eval's portable diagnostic]
with bbtree's single-thread map compiled for `x86_64-unknown-none`. That target selects the
non-SSE search paths and disables vector registers. It supports `get_hit`,
`get_miss`, `random_insert`, and `iterate_next`; the generated keys, probes,
values, checksums, and CSV columns match the portable diagnostic. Setup,
checks, and destruction run outside the timed region. Each operation's loop
runs in the target code, with one host-to-target call per measurement.
The insertion loop calls fallible `try_insert` and checks each result; the
portable diagnostic calls `insert`, so insertion timings include this difference.

```text
Linux timing and inputs  ->  C ABI  ->  freestanding scalar map
Linux allocator          <-  C ABI  <-  freestanding page requests
```

From the repository root on Linux x86-64, use bbtree’s Rust toolchain and
install its `x86_64-unknown-none` target. The build uses Python 3, GNU `nm`,
`objdump`, and a C linker.

```sh
rustup target add x86_64-unknown-none
bbtree/kernel-bench/build
taskset -c 0 bbtree/kernel-bench/target/bbtree-scalar-kernel get_hit 2000000
```

Choose a CPU allowed by `taskset -pc $$`. The last argument is the number of
initial entries; it defaults to 2,000,000. Small sizes of at least four are
useful for checking the harness. Run selected benchmarks with other builds
and benchmarks idle, and keep each timed invocation under five minutes.

The freestanding build explicitly sets
`-Ctarget-feature=-sse,-sse2,-avx,-avx2,-avx512f,-avx512bw` so bbtree's
`cfg(target_feature)` checks compile out its SIMD intrinsics. It also sets
`-Cno-vectorize-loops` and `-Cno-vectorize-slp` to disable LLVM's automatic
vectorization, then checks both generated object archives for vector registers
and SIMD state instructions.

The host executable supplies the timer, allocator, and libc memory routines.
Those host routines may use SIMD, and their costs can differ from the kernel's.
The separate archive link also limits cross-crate inlining compared with the
portable diagnostic's thin LTO.

The bridge passes only integers and pointers through the C ABI. It links the
freestanding Rust core alongside the host runtime, and aliases the target
allocation-failure handler to a host abort function. The build discovers that
symbol and fails if it cannot identify it uniquely. Both sides use the same
Rust toolchain because the bridge relies on its object and linker conventions.

[bbtree-eval's portable diagnostic]: https://github.com/XiangpengHao/bbtree-eval/tree/main/diagnostics/portable
