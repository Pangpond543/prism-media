#!/usr/bin/env bash
# List Thai t!("…") strings in studio/player/shell with no English entry (shell/src/lang_en*.rs).
cd "$(dirname "$0")/.."
grep -rhoE '(^|[^a-z_])t!\("([^"]|\\")*' studio/src player/src shell/src | sed -E 's/^.?t!\("//' | grep -E '[ก-๛]' | sort -u | while IFS= read -r s; do
  grep -qF "(\"$s\"," shell/src/lang_en.rs shell/src/lang_en_app.rs player/src/*.rs || echo "$s"
done
