#!/bin/sh
# Count only executable lines in the real CLI. ATM supplies a fresh counter directory.
set -eu
: "${GOCOVERDIR:?cover-diff: GOCOVERDIR is not set}"
host=$(rustc -vV | awk '/^host:/ {print $2}')
tools="$(rustc --print sysroot)/lib/rustlib/$host/bin"
if [ ! -x "$tools/llvm-profdata" ]; then
    echo "cover-diff: run rustup component add llvm-tools-preview" >&2
    exit 1
fi
if ! find "$GOCOVERDIR" -name '*.profraw' -size +0c -print | grep -q .; then
    echo "cover-diff: no coverage data in GOCOVERDIR; no end-to-end run of the real atm binary happened"
    exit 1
fi
bin=target/e2e/debug/atm
data=$GOCOVERDIR/atm.profdata
profile=$GOCOVERDIR/atm.lcov
"$tools/llvm-profdata" merge -sparse "$GOCOVERDIR"/*.profraw -o "$data"
"$tools/llvm-cov" export -format=lcov -instr-profile="$data" "$bin" > "$profile"
if ! grep -q '^DA:' "$profile"; then
    echo "cover-diff: no end-to-end coverage data"
    exit 1
fi
if [ "${1:-}" = --report ]; then
    cp "$profile" cover-main.lcov
    "$tools/llvm-cov" show -instr-profile="$data" "$bin" > cover-main.txt
    exit
fi
base=${ATM_COVER_BASE:-$(git merge-base HEAD origin/main)}
git diff --no-color -U0 "$base" -- 'src/*.rs' > "$GOCOVERDIR/changes.diff"
awk -v top="$(pwd -P)/" -v logical="$PWD/" '
    NR == FNR {
        if (/^SF:/) {
            file=substr($0,4)
            if (index(file,top)==1) file=substr(file,length(top)+1)
            if (index(file,logical)==1) file=substr(file,length(logical)+1)
        }
        if (/^DA:/) {
            split(substr($0,4),d,",")
            hits[file,d[1]]+=d[2]
            if (file ~ /^src\//) found=1
        }
        next
    }
    /^\+\+\+ b\// {file=substr($0,7); next}
    /^@@ / {line=substr($3,2)+0; next}
    /^\+/ {
        if ((file,line) in hits) {
            counted++
            if (!hits[file,line]) {
                if (!miss++) print "cover-diff: these changed lines are not executed by any end-to-end run of the real atm binary. Delete them, or write the end-to-end test that reaches them from a real atm command."
                print file ":" line
            }
        }
        line++
    }
    END {
        if (!found) {print "cover-diff: no source paths match this checkout"; exit 1}
        if (miss) exit 1
        print "cover-diff: " counted+0 " changed executable lines, all executed by an end-to-end run"
    }
' "$profile" "$GOCOVERDIR/changes.diff"
