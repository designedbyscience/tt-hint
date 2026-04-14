#!/usr/bin/env bash
# tt-hint font corpus setup
# Run from the root of the tt-hint project: bash setup-corpus.sh
#
# Populates tests/corpus/ with fonts organized by tier.
# Tiers 1-3 are fully automated (open-licensed fonts).
# Tier 4 requires manual steps — instructions printed at the end.

set -euo pipefail

CORPUS_DIR="tests/corpus"
mkdir -p "$CORPUS_DIR/tier1" "$CORPUS_DIR/tier2" "$CORPUS_DIR/tier3" "$CORPUS_DIR/tier4"

echo "=== Tier 1: Liberation Fonts (already on most Linux systems) ==="
# Liberation fonts ship with most Linux distros and are metrics-compatible
# with Arial/Times New Roman. Well-behaved hinting, good starting point.

LIBERATION_SRC="/usr/share/fonts/truetype/liberation"
if [ -d "$LIBERATION_SRC" ]; then
  cp "$LIBERATION_SRC"/LiberationSans-Regular.ttf    "$CORPUS_DIR/tier1/"
  cp "$LIBERATION_SRC"/LiberationSans-Bold.ttf       "$CORPUS_DIR/tier1/"
  cp "$LIBERATION_SRC"/LiberationSerif-Regular.ttf   "$CORPUS_DIR/tier1/"
  cp "$LIBERATION_SRC"/LiberationSerif-Bold.ttf      "$CORPUS_DIR/tier1/"
  cp "$LIBERATION_SRC"/LiberationMono-Regular.ttf    "$CORPUS_DIR/tier1/"
  echo "  Copied Liberation Sans, Serif, Mono (Regular + Bold)"
else
  # Fallback: download from GitHub
  echo "  Liberation not found locally, downloading..."
  BASE="https://github.com/liberationfonts/liberation-fonts/raw/main/liberation-fonts-ttf"
  for f in LiberationSans-Regular LiberationSans-Bold LiberationSerif-Regular LiberationSerif-Bold LiberationMono-Regular; do
    curl -sL "$BASE/$f.ttf" -o "$CORPUS_DIR/tier1/$f.ttf"
    echo "    Downloaded $f.ttf"
  done
fi

echo ""
echo "=== Tier 2: DejaVu Fonts ==="
# DejaVu is a widely tested open-source family with comprehensive Unicode
# coverage. More complex hinting than Liberation. Good stress-testing step.

DEJAVU_SRC="/usr/share/fonts/truetype/dejavu"
if [ -d "$DEJAVU_SRC" ]; then
  cp "$DEJAVU_SRC"/DejaVuSans.ttf          "$CORPUS_DIR/tier2/"
  cp "$DEJAVU_SRC"/DejaVuSans-Bold.ttf     "$CORPUS_DIR/tier2/"
  cp "$DEJAVU_SRC"/DejaVuSerif.ttf         "$CORPUS_DIR/tier2/"
  cp "$DEJAVU_SRC"/DejaVuSerif-Bold.ttf    "$CORPUS_DIR/tier2/"
  cp "$DEJAVU_SRC"/DejaVuSansMono.ttf      "$CORPUS_DIR/tier2/"
  echo "  Copied DejaVu Sans, Serif, SansMono (Regular + Bold)"
else
  echo "  DejaVu not found locally, installing..."
  sudo apt-get install -y fonts-dejavu 2>/dev/null || echo "  Install failed, skipping DejaVu"
fi

echo ""
echo "=== Tier 3: Google Fonts (diverse, real-world, static TTFs) ==="
# A curated set of Google Fonts that still ship static (non-variable) TTFs.
# Chosen for variety: serif, sans-serif, monospace, different hinting styles.
# IBM Plex and Fira were designed with screen rendering in mind — good
# middle-ground between Tier 2 and Tier 4 complexity.

download_font() {
  local url="$1"
  local dest="$CORPUS_DIR/tier3/$(basename "$url")"
  if [ ! -f "$dest" ]; then
    curl -sL "$url" -o "$dest"
    echo "  Downloaded $(basename "$url")"
  else
    echo "  Already exists: $(basename "$url")"
  fi
}

# PT Family — Paratype, excellent Latin+Cyrillic hinting
download_font "https://github.com/google/fonts/raw/main/ofl/ptsans/PT_Sans-Web-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/ptsans/PT_Sans-Web-Bold.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/ptserif/PT_Serif-Web-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/ptserif/PT_Serif-Web-Bold.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/ptmono/PTM55FT.ttf"

# Lato — widely deployed, good weight range for stress testing
download_font "https://github.com/google/fonts/raw/main/ofl/lato/Lato-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/lato/Lato-Bold.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/lato/Lato-Light.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/lato/Lato-Black.ttf"

# Crimson Text — old-style serif, complex curves
download_font "https://github.com/google/fonts/raw/main/ofl/crimsontext/CrimsonText-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/crimsontext/CrimsonText-Bold.ttf"

# Arvo — slab serif, geometric, different hinting demands than transitional serifs
download_font "https://github.com/google/fonts/raw/main/ofl/arvo/Arvo-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/arvo/Arvo-Bold.ttf"

# Fira Sans + Mono — designed for screen, humanist proportions
download_font "https://github.com/google/fonts/raw/main/ofl/firasans/FiraSans-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/firasans/FiraSans-Bold.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/firasans/FiraSans-Light.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/firamono/FiraMono-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/firamono/FiraMono-Bold.ttf"

# IBM Plex — professionally hinted, designed for screen rendering
download_font "https://github.com/google/fonts/raw/main/ofl/ibmplexmono/IBMPlexMono-Regular.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/ibmplexmono/IBMPlexMono-Bold.ttf"
download_font "https://github.com/google/fonts/raw/main/ofl/ibmplexmono/IBMPlexMono-Light.ttf"

echo ""
echo "=== Tier 4: Microsoft Core + ClearType Fonts ==="
echo "  These require manual steps due to licensing."
echo ""
echo "  --- Group A: Core web fonts (Verdana, Georgia, Tahoma) ---"
echo "  These are freely downloadable from Microsoft under their EULA."
echo "  On macOS (your machine), they are already installed:"
echo ""
echo "    /Library/Fonts/Verdana.ttf"
echo "    /Library/Fonts/Verdana Bold.ttf"
echo "    /Library/Fonts/Georgia.ttf"
echo "    /Library/Fonts/Georgia Bold.ttf"
echo "    /Library/Fonts/Tahoma.ttf"
echo "    /Library/Fonts/Arial.ttf"
echo "    /Library/Fonts/Arial Bold.ttf"
echo "    /Library/Fonts/Times New Roman.ttf"
echo ""
echo "  Copy them manually into: $CORPUS_DIR/tier4/"
echo "  Example:"
echo '    cp "/Library/Fonts/Verdana.ttf" tests/corpus/tier4/'
echo '    cp "/Library/Fonts/Georgia.ttf" tests/corpus/tier4/'
echo '    cp "/Library/Fonts/Tahoma.ttf" tests/corpus/tier4/'
echo '    cp "/Library/Fonts/Arial.ttf" tests/corpus/tier4/'
echo ""
echo "  --- Group B: ClearType collection ---"
echo "  Calibri, Cambria, Consolas, Constantia, Corbel, Candara"
echo "  Ship with macOS (some) and Windows. On macOS:"
echo ""
echo "    /Library/Fonts/Calibri.ttf    (may be .ttc)"
echo "    /Library/Fonts/Cambria.ttc"
echo "    /Library/Fonts/Consolas.ttf"
echo "    /Library/Fonts/Constantia.ttf"
echo ""
echo "  These are the most adversarial fonts for hinting. Only tackle"
echo "  after Tier 3 is stable."
echo ""

echo "=== Summary ==="
echo "Tier 1 fonts: $(ls "$CORPUS_DIR/tier1" 2>/dev/null | wc -l)"
echo "Tier 2 fonts: $(ls "$CORPUS_DIR/tier2" 2>/dev/null | wc -l)"
echo "Tier 3 fonts: $(ls "$CORPUS_DIR/tier3" 2>/dev/null | wc -l)"
echo "Tier 4 fonts: $(ls "$CORPUS_DIR/tier4" 2>/dev/null | wc -l) (manual step required)"
echo ""
echo "Corpus ready. Tier 1+2 are on system. Tier 3 downloaded."
echo "Complete Tier 4 manually using the paths above."
