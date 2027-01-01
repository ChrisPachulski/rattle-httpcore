#!/bin/bash
# Builds the four programs and times them. Run it on x86-64 Linux, in this folder:
#   RATTLE=/path/to/rattle/rattle OUT=/some/folder ./run.sh build
#   OUT=/some/folder ./run.sh measure > raw.txt
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT"
if [ "$1" = build ]; then
    (cd "$here/.." && bazel --output_base="$OUT/bazel-httpcore" build --override_module=rattle="$RATTLE" ${DISK:+--disk_cache=$DISK} //bench:bench_httpcore)
    install -m 755 "$here/../bazel-bin/bench/bench_httpcore" "$OUT/httpcore-ours-rattle"
    export CARGO_TARGET_DIR=$OUT/cargo
    (cd "$here" && cargo build --release) && install -m 755 "$CARGO_TARGET_DIR/release/bench_httpcore" "$OUT/httpcore-ours-rustc"
    original=$CARGO_TARGET_DIR/release/bench_httpcore_original
    (cd "$here/original" && cargo build --release) && install -m 755 "$original" "$OUT/httpcore-hyper-rustc"
    (cd "$here/original" && cargo build --release --features bare) && install -m 755 "$original" "$OUT/httpcore-httparse-rustc"
    exit
fi
# Other programs that take the same arguments can stand in OUT too, as httpcore-NAME. They are named in EXTRA.
# One that can't read an input is left out for it.
for run in 1 2 3 4 5 6 7; do
    for what in small browser response chunks-64 chunks-16k; do
        for program in hyper-rustc httparse-rustc ours-rustc ours-rattle ${EXTRA:-}; do
            if line=$("$OUT/httpcore-$program" $what 15 2>/dev/null); then
                echo "$run $what $program $line"
            fi
        done
    done
done
