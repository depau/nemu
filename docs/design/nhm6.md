# Skin: 3330 Arctic Silver (Nokia 3330, NHM-6)

`nhm6.svg` follows [the skin format](README.md) and the idle, pressed and `lit`
states of [the 3310](nhm5.md). It is a new cover drawing built from Nemu's 3310
geometry, not a tracing or an embedded photograph. Artwork is GPL-3.0-or-later.

## Sources and evidence

Visited 2027-01-01. H means two sources agree, M one source, I an inference,
including a measurement estimated from a photograph rather than a dimensioned drawing.

- **M, construction and original cover name:** Nokia, *3310/3330/3410 Service
  Manual*, approved 2.0, 27 May 2002, pp. 6–8, [ManualMachine mirror](https://manualmachine.com/nokia/3310/200778-service-manual-level-2-v2/).
  Copyright Nokia; all rights reserved. Page 8 lists Arctic Silver A-cover
  9452037. Page 6 lists display assembly 4850123 for both 3310 and 3330;
  both use English keymat 9790420. The 3330 A-cover has its own part number.
- **M, front appearance:** [Mobile Phone Museum, Nokia 3330](https://www.mobilephonemuseum.com/phone-detail/3330),
  [front photograph](https://static-mpm-optimized.s3.eu-west-2.amazonaws.com/92d94184-f55b-4cb1-8a6e-c214ed407d35_large.png).
  Photographer not named; no open licence stated, all rights reserved.
  I saw a pale silver front, dark navy frame around the upper face and
  navigation keys, five separate earpiece holes, silver logo plate, twelve
  pale oval keys, blue Navi mark, C and a slanted two-way scroll rocker.
  The museum does not identify this cover by its factory colour name;
  matching it to Arctic Silver is **I**, not proof from the photograph.
- **M, size:** [GSMArena, 3330 specifications](https://www.gsmarena.com/nokia_3330-239.php):
  113 × 48 × 22 mm. Copyright GSMArena; no open licence stated.
- **M, additional retail reference:** [GSMArena's official image gallery](https://www.gsmarena.com/nokia_3330-pictures-239.php).
  Copyright Nokia/GSMArena; no open licence stated. Its picture shows a
  transparent promotional football cover, not the silver retail cover;
  it is not the colour reference for this skin.

No source picture or manufacturer's drawing is distributed with the skin.
The shared outline, keypad, legends and logo are Nemu artwork from `nhm5.svg`;
its Liberation Sans outlines (OFL-1.1) and public-domain wordmark source remain
credited in `nhm5.md`. Nokia's name and wordmark remain its trademarks.

## Dimensions and regions

10 units = 1 mm. `viewBox="0 0 480 1130"` is the 48 × 113 mm shell, with
no added top protrusion. Power has an invisible touch region along the top
edge; it does not draw an antenna or an exaggerated power button.
`body` fills the viewBox, transparent outside the shell. Named live geometry
has no transforms. Each `key_*` starts with its permanent invisible touch
rectangle. Artwork and pressed states remain inside it.

The shared keymat and display assembly justify reusing the 3310 layout;
exact cover curves and optical margins remain **I**. `screen` is
`[72, 300, 336, 234]`, and `screen_frame` is `[70, 298, 340, 238]`.
The frame covers only the edge of the glass. The assumed 84 × 48 dots,
non-square dot shape, four horizontal border cells and two vertical border
cells are inherited from `nhm5.md`, not newly measured on a lit 3330.

Touch rectangles follow the 3310 table in `nhm5.md`, with 14 subtracted from
each y-coordinate to remove its extra top margin. Power remains
`[132, 0, 216, 44]`. The names are `menu`, `clear`, `up`, `down`, top power
named `end`, `0`–`9`, `star`, `hash` (17 total).
This is the single-Navi-key arrangement, not the 3410's two selection keys.
`end` is the current DCT3 power-key name, not a drawn red call-end key.

## Materials and states

| Part | Colour | Evidence |
| --- | --- | --- |
| Silver shell | `#c5c6bf`, centre `#d4d5ce`, edge `#92948e` | I, chosen by eye from the museum photograph |
| Upper face | `#c8c9c1` | I, pale silver; no claim of colour calibration |
| Navy bezel and navigation bowl | `#303347` to `#242738` | I, museum photograph |
| Glass edge | `#737769` | I, museum photograph |
| Keys and legends | 3310 silver gradient, dark green `#1d4a38` | I, shared keymat; inherited artwork |
| Navi stroke | `#2c9dc6` | I, museum photograph and inherited keymat |
| LCD unlit | `#7b866a` | I, inherited from the shared 3310 display |
| Key illumination | `#35a51d`, centre stronger | I, inherited from the 3310; no lit 3330 reference |

Idle has no key illumination. Pressed keys darken and their faces appear
slightly recessed; `lit` illuminates only legends and small key gaps. The
first touch rect never becomes visible. The separate top power touch region
is accessible in all states, without a front-visible protrusion.

## Render and checks

Use the existing tool, without changing its format:

```sh
app/shared/render-skin.sh docs/design/nhm6.svg eu.depau.nemu.nhm6-silver NHM-6 '3330 Arctic Silver' screen_frame OUTPUT
```

This produces idle, pressed, overlay, lit and `skin.json`. The build and
built-in picker registry name it `3330 Arctic Silver` for NHM-6. Until the
NHM-6 model is available, review these sheets rather than attaching the skin
to the wrong model.

Uniformly scaled comparisons at 900 and 300 px show the narrow lower shell,
twelve staggered ovals, navy bowl and five holes. The render is flatter and
cleaner than the worn museum phone. The museum photograph is slightly wider
relative to height; it has not been stretched to disguise that difference.

## Uncertainties

- Factory name of the photographed cover and which colour sold most widely.
- Precise metallic silver and navy under neutral light; no calibrated sample.
- The 3330's optical LCD margins and lighting, inherited rather than measured.
- Small cover curvature, key relief and the museum camera's perspective.
- The reused 3310 key outlines are idealised ellipses; the real outer keys
  are slightly asymmetric. No new mechanical dimension is claimed for them.
