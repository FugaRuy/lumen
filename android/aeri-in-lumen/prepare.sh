#!/usr/bin/env bash
# Aeri comes from its own repository (android/aeri, a submodule at the commit of a release). Nothing of it is copied into Lumen's.
# This makes it ready to be built along with Lumen: one small change (patches/lumen.patch, README.md), and the licences its own page shows.
set -euo pipefail
cd "$(dirname "$0")/../aeri"
git checkout -q -- . && git clean -qfd
git apply --whitespace=nowarn ../aeri-in-lumen/patches/lumen.patch
L=../aeri-in-lumen/build/assets/licenses ; rm -rf "$L" ; mkdir -p "$L"
cp THIRD_PARTY_NOTICES.md LICENSE licenses/Apache-2.0.txt licenses/OFL-1.1.txt "$L/" ; cp solver/src/main/cpp/quickjs/LICENSE "$L/QuickJS.txt"
python3 -I - "$L/Unicode-3.0.txt" <<'PY'
import sys
t = open("solver/src/main/cpp/quickjs/libunicode-table.h").read().replace("\r\n", "\n")
a, b = "/*\nUNICODE LICENSE", "\n*/"
i = t.index(a) + len(a)
open(sys.argv[1], "w").write("UNICODE LICENSE" + t[i:t.index(b, i)] + "\n")
PY
python3 -I ../aeri-in-lumen/colours.py "$(sed -n 's/^material-color *= *"\(.*\)"/\1/p' gradle/libs.versions.toml)" ../aeri-in-lumen/build/libs/colours.jar
echo "Aeri $(sed -n 's/^val appVersion = "\(.*\)"/\1/p' app/build.gradle.kts) is ready."
