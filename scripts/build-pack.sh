#!/usr/bin/env bash
# Reproducible build of the en-fr data pack and its release assets.
#
# Usage: scripts/build-pack.sh [WORK_DIR]      (WORK_DIR or $WORK, default ./build)
# Env:   KAIKKI_VERSION   override the version (default: Last-Modified of the English dump, YYYY.MM.DD)
#        FULL=1          keep every headword (default: slim, only headwords with a translation)
#        TATOEBA_DATE     override the Tatoeba export date (default: Last-Modified of the links file)
#
# Needs: curl, gzip, bunzip2, zstd, sha256sum, cargo.
# Outputs in WORK_DIR: qamus-en-fr.sqlite, qamus-en-fr.sqlite.zst, qamus-en-fr.sqlite.zst.sha256,
#                      manifest.json, NOTICE.txt, LICENSE-DATA.txt
set -euo pipefail

REPO_URL="https://github.com/korex-f/qamus"
UA="qamus-pack-build ($REPO_URL)"
NAME="en-fr"
PACK_URL="$REPO_URL/releases/download/packs/qamus-$NAME.sqlite.zst"

EN_URL="https://kaikki.org/dictionary/English/kaikki.org-dictionary-English.jsonl.gz"
FR_URL="https://kaikki.org/dictionary/French/kaikki.org-dictionary-French.jsonl.gz"
TB="https://downloads.tatoeba.org/exports/per_language"
TB_ENG_URL="$TB/eng/eng_sentences_detailed.tsv.bz2"
TB_FRA_URL="$TB/fra/fra_sentences_detailed.tsv.bz2"
TB_LINKS_URL="$TB/eng/eng-fra_links.tsv.bz2"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${1:-${WORK:-./build}}"
mkdir -p "$WORK/tatoeba"
WORK="$(cd "$WORK" && pwd)"
TBDIR="$WORK/tatoeba"

fetch() { # url dest
  echo ">> download $1"
  curl -fsSL -A "$UA" -C - --retry 30 --retry-delay 20 --retry-all-errors -o "$2" "$1"
}

# Last-Modified of a URL as YYYY.MM.DD (empty when unavailable).
last_modified() { # url fmt
  local lm
  lm="$(curl -fsIL -A "$UA" --retry 3 "$1" | tr -d '\r' | awk -F': ' 'tolower($1)=="last-modified"{v=$2} END{print v}')"
  [ -n "$lm" ] && date -u -d "$lm" +"$2"
}

# 1. Download
fetch "$EN_URL" "$WORK/kaikki-English.jsonl.gz"
fetch "$FR_URL" "$WORK/kaikki-French.jsonl.gz"
fetch "$TB_ENG_URL" "$TBDIR/eng_sentences_detailed.tsv.bz2"
fetch "$TB_FRA_URL" "$TBDIR/fra_sentences_detailed.tsv.bz2"
fetch "$TB_LINKS_URL" "$TBDIR/eng-fra_links.tsv.bz2"

# 2. Verify and decompress
gzip -t "$WORK/kaikki-English.jsonl.gz"
gzip -t "$WORK/kaikki-French.jsonl.gz"
for f in eng_sentences_detailed fra_sentences_detailed eng-fra_links; do
  bunzip2 -kf "$TBDIR/$f.tsv.bz2"
done

# 3. Versions
VERSION="${KAIKKI_VERSION:-$(last_modified "$EN_URL" %Y.%m.%d || true)}"
TATOEBA_DATE="${TATOEBA_DATE:-$(last_modified "$TB_LINKS_URL" %Y-%m-%d || true)}"
[ -n "$VERSION" ] || { echo "cannot determine Kaikki version; set KAIKKI_VERSION" >&2; exit 1; }
[ -n "$TATOEBA_DATE" ] || { echo "cannot determine Tatoeba date; set TATOEBA_DATE" >&2; exit 1; }
echo ">> version=$VERSION tatoeba=$TATOEBA_DATE"

# 4. Build the pack
SQLITE="$WORK/qamus-$NAME.sqlite"
(cd "$ROOT" && cargo run --release -p qamus-pack -- build \
  --en "$WORK/kaikki-English.jsonl.gz" \
  --fr "$WORK/kaikki-French.jsonl.gz" \
  --tatoeba-dir "$TBDIR" \
  --tatoeba-date "$TATOEBA_DATE" \
  --version "$VERSION" \
  --name "$NAME" \
  --out "$SQLITE" \
  $([ "${FULL:-0}" = 1 ] && echo --full))

# 5. Package. --long=27 (128 MiB window): ruzstd (the installer's decoder) accepts any
# window up to the zstd maximum, so long-distance matching is safe for `qamus data install`.
ZST="$SQLITE.zst"
zstd -19 --long=27 -T0 -f -q -o "$ZST" "$SQLITE"
(cd "$WORK" && sha256sum "qamus-$NAME.sqlite.zst" > "qamus-$NAME.sqlite.zst.sha256")
SHA="$(cut -d' ' -f1 "$ZST.sha256")"
SIZE="$(stat -c %s "$ZST")"
USIZE="$(stat -c %s "$SQLITE")"

LICENSE_STR="CC BY-SA 4.0 (Wiktionary via Kaikki); Tatoeba sentences: CC BY 2.0 FR"
cat > "$WORK/manifest.json" <<JSON
{"packs":[{"name":"$NAME","version":"$VERSION","url":"$PACK_URL","sha256":"$SHA","size":$SIZE,"uncompressed_size":$USIZE,"license":"$LICENSE_STR"}]}
JSON

cat > "$WORK/NOTICE.txt" <<EOF
qamus data pack: $NAME (version $VERSION, Tatoeba export $TATOEBA_DATE)

This pack is a database derived from the following sources. It is distributed
separately from the qamus program (MIT OR Apache-2.0) and is NOT covered by
the program's licence.

1. Wiktionary (English and French entries)
   Text from Wiktionary, (c) Wiktionary contributors, licensed CC BY-SA 4.0.
   Extracted by Wiktextract and distributed by Kaikki (https://kaikki.org).
   Citation: Tatu Ylonen, "Wiktextract: Wiktionary as Machine-Readable
   Structured Data", Proceedings of the 13th Conference on Language Resources
   and Evaluation (LREC 2022), pp. 1317-1325.
   Changes made: entries were filtered, restructured into a SQLite schema
   (senses, translations, forms, examples), and quotations were dropped.
   Licence: https://creativecommons.org/licenses/by-sa/4.0/legalcode

2. Tatoeba (example sentences and their translations)
   Sentences from https://tatoeba.org, licensed CC BY 2.0 FR. The author of
   each sentence and of each translation is stored in the pack next to the
   sentence (columns author and translation_author) and shown by
   'qamus --about' and '--json'.
   Licence: https://creativecommons.org/licenses/by/2.0/fr/legalcode

Full licence texts are linked above and in LICENSE-DATA.txt.
This is not legal advice.
EOF

cat > "$WORK/LICENSE-DATA.txt" <<EOF
Licence of the qamus data pack "$NAME" (version $VERSION)

Dictionary content (Wiktionary via Kaikki):
  Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)
  Summary: https://creativecommons.org/licenses/by-sa/4.0/
  Legal code: https://creativecommons.org/licenses/by-sa/4.0/legalcode

Example sentences (Tatoeba):
  Creative Commons Attribution 2.0 France (CC BY 2.0 FR)
  Summary: https://creativecommons.org/licenses/by/2.0/fr/
  Legal code: https://creativecommons.org/licenses/by/2.0/fr/legalcode
  Each sentence keeps its author credit inside the pack.

Attribution and changes: see NOTICE.txt.
EOF

# 6. Summary
sz() { du -h "$1" | cut -f1; }
echo
echo "== Summary =="
for f in "$WORK/kaikki-English.jsonl.gz" "$WORK/kaikki-French.jsonl.gz" \
  "$TBDIR/eng_sentences_detailed.tsv.bz2" "$TBDIR/fra_sentences_detailed.tsv.bz2" \
  "$TBDIR/eng-fra_links.tsv.bz2"; do
  printf '  input  %-45s %s\n' "$(basename "$f")" "$(sz "$f")"
done
printf '  pack   %-45s %s (%s bytes)\n' "$(basename "$SQLITE")" "$(sz "$SQLITE")" "$USIZE"
printf '  asset  %-45s %s (%s bytes)\n' "$(basename "$ZST")" "$(sz "$ZST")" "$SIZE"
echo "  sha256 $SHA"
echo "  version $VERSION, tatoeba $TATOEBA_DATE"
