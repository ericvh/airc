#!/usr/bin/env bash
# Fresh topology, checklist state and three desktops with the release dialog
# answered. Prints the DM channel from Alice to Bob.
set -euo pipefail
cd "$(dirname "$0")"
./ft.sh down; ./ft.sh up
dm=$(./desktop-setup.sh | tail -1)
for p in alice bob charlie; do ./gui.sh "$p" start; ./gui.sh "$p" click 669 437; done
echo "$dm"
