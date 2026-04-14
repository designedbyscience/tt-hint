# Font Corpus

The `tests/corpus/` tree holds fonts used by tt-hint's integration and
parity tests. Fonts are organized by the tiering scheme in `CLAUDE.md`
§ "Font corpus progression".

## Tier 1 — well-behaved open-source fonts

`tests/corpus/tier1/`

| File                              | Source                                                           | License |
|-----------------------------------|------------------------------------------------------------------|---------|
| `LiberationSans-Regular.ttf`      | Debian `fonts-liberation2` v2.1.5-1 package (upstream Liberation 2.1.5) | SIL OFL 1.1 |
| `LiberationSans-Bold.ttf`         | ibid.                                                            | SIL OFL 1.1 |
| `LiberationSerif-Regular.ttf`     | ibid.                                                            | SIL OFL 1.1 |
| `LiberationSerif-Bold.ttf`        | ibid.                                                            | SIL OFL 1.1 |
| `LiberationMono-Regular.ttf`      | ibid.                                                            | SIL OFL 1.1 |

These fonts were extracted from the Debian `fonts-liberation2_2.1.5-1_all.deb`
package (https://deb.debian.org/debian/pool/main/f/fonts-liberation2/)
because the `liberation-fonts` GitHub release tarballs no longer attach
built `.ttf` assets. If the corpus needs to be regenerated:

```sh
curl -sSL -o /tmp/fl.deb \
    https://deb.debian.org/debian/pool/main/f/fonts-liberation2/fonts-liberation2_2.1.5-1_all.deb
mkdir -p /tmp/fl && cd /tmp/fl && ar x /tmp/fl.deb
tar xJf data.tar.xz ./usr/share/fonts/truetype/liberation2
cp usr/share/fonts/truetype/liberation2/Liberation{Sans,Serif,Mono}*.ttf \
   $REPO/tests/corpus/tier1/
```

## Tier 2 — complex but documented

`tests/corpus/tier2/` — currently empty. DejaVu Sans belongs here when
Phase 5 parity work begins.

## Tier 3 — Google Fonts automation corpus

`tests/corpus/tier3/` — Google Fonts collection excerpts (Arvo, CrimsonText,
FiraMono, FiraSans, IBMPlexMono, Lato, PT_Sans, PT_Serif). All SIL OFL 1.1.
Used for automated tier3 diffing in Phase 5.

## Tier 4 — adversarial

`tests/corpus/tier4/` — currently empty. Verdana/Georgia/Tahoma/ClearType
collection go here once testing progresses to Phase 6. These fonts are
**not** redistributable; Phase-6 test runs will pull them from a
user-specified path via env var.
