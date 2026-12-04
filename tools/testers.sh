#!/bin/bash
# Android closed test sign-ups (from the site's form), stored in the sync server's D1.
#   tools/testers.sh            # list the ones not yet added to the Play Console tester list
#   tools/testers.sh all        # list everyone
#   tools/testers.sh added      # mark all listed-as-new as added (after pasting them into Play Console)
#   tools/testers.sh delete <email>   # remove someone (asked to be taken off)
set -euo pipefail
cd "$(dirname "$0")/../sync"
q() { npx wrangler d1 execute zsp-sync --remote --json --command "$1" 2>/dev/null; }
case "${1:-new}" in
  new)   q "SELECT email, datetime(created/1000,'unixepoch','+8 hours') AS signed_up FROM testers WHERE added IS NULL ORDER BY created" \
           | node -e 'const r=JSON.parse(require("fs").readFileSync(0))[0].results; r.forEach(x=>console.log(x.email+"\t"+x.signed_up)); console.error(r.length+" 位還沒加進 Play Console；email 一行一個："); console.error(r.map(x=>x.email).join(","))' ;;
  all)   q "SELECT email, datetime(created/1000,'unixepoch','+8 hours') AS signed_up, added IS NOT NULL AS added FROM testers ORDER BY created" \
           | node -e 'const r=JSON.parse(require("fs").readFileSync(0))[0].results; r.forEach(x=>console.log(x.email+"\t"+x.signed_up+"\t"+(x.added?"已加入":"待加入"))); console.error(r.length+" 位")' ;;
  added) q "UPDATE testers SET added = $(date +%s)000 WHERE added IS NULL" >/dev/null && echo "已標記" ;;
  delete) [ -n "${2:-}" ] || { echo "用法：tools/testers.sh delete <email>" >&2; exit 2; }
          e=$(printf '%s' "$2" | tr 'A-Z' 'a-z' | sed "s/'/''/g")
          q "DELETE FROM testers WHERE email = '$e'" >/dev/null && echo "已刪除 $e" ;;
  *) sed -n '2,7p' "$0"; exit 2 ;;
esac
