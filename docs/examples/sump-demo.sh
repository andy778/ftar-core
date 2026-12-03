#!/usr/bin/env bash
# Walk through docs/AI-EXAMPLE.md: the same sump as a fault tree from its description and from its code.
#
#   docs/examples/sump-demo.sh          step through, then open the code-derived tree in the GUI
#   docs/examples/sump-demo.sh --batch  no pauses, no GUI
set -euo pipefail

batch=false
[[ "${1:-}" == "--batch" ]] && batch=true

examples=$(cd "$(dirname "$0")" && pwd)
cd "$examples/../.."
cargo build -q -p ftar-cli
ftar="$PWD/target/debug/ftar"

heading() { printf '\n\033[1;36m== %s ==\033[0m\n' "$1"; }
pause() { $batch || read -rp $'\n[Enter] ' _; }

heading "1. The controller code the agent read (sump-controller.rs)"
sed -n '/pub fn tick/,$p' "$examples/sump-controller.rs"
pause

heading "2. Replay the agent's MCP tool calls (sump-from-code.json)"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$examples/sump-from-code.json" "$work"
(cd "$work" && "$ftar" run sump-from-code.json) > "$work/steps.json"
grep -o '"tool": "[a-z_]*"' "$work/steps.json" | cut -d'"' -f4 | sort | uniq -c | sort -rn
echo "$(grep -c '"tool":' "$work/steps.json") calls, $(grep -c '"ok": false' "$work/steps.json" || true) failed"
if diff -q --strip-trailing-cr "$work/sump-from-code.ftt" "$examples/sump-from-code.ftt" > /dev/null; then
  echo "-> the rebuilt tree is identical to the committed sump-from-code.ftt"
else
  echo "-> the rebuilt tree differs from the committed sump-from-code.ftt" >&2
  exit 1
fi
pause

heading "3. Tree from the description (sump-pump.ftt)"
"$ftar" cutsets "$examples/sump-pump.ftt"
"$ftar" prob "$examples/sump-pump.ftt" | grep 'Exact value'
pause

heading "4. Tree from the code (sump-from-code.ftt)"
"$ftar" cutsets "$examples/sump-from-code.ftt"
"$ftar" prob "$examples/sump-from-code.ftt" | sed -n '/Exact value/,$p'

heading "Summary"
echo "From the description: 10 cut sets, P(flood) = 0.016256"
echo "From the code:         6 cut sets, P(flood) = 0.043229"
echo "The backup waits on the main relay, so a main pump failure alone floods the basement."

if ! $batch; then
  echo
  echo "Opening the code-derived tree in the GUI..."
  cargo run -q -p ftar-gui -- "$examples/sump-from-code.ftt"
fi
