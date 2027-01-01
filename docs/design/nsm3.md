# Skin: 8210 Blue (Nokia 8210, NSM-3)

`nsm3.svg` follows [the skin format](README.md). It is original front artwork,
not a resized 3310, a tracing, or an embedded photograph. It has idle, pressed
and `lit` layers. Artwork is GPL-3.0-or-later.

## Sources and evidence

All visited 2027-01-01. H means two sources agree, M one source, I an inference
or a photographic estimate rather than a manufacturer's dimension.

- **M, authoritative key names and placement:** Nokia, *8210 User's guide*,
  9352346, issue 4, ©2000, pp. 11–12 ([PDF, Telefonguru mirror](https://www.telefonguru.hu/manuals/nokia_8210_en.pdf)).
  Copyright Nokia, all rights reserved. I saw the top power key and the two
  separate volume buttons on the upper left side in its drawing. The text
  distinguishes selection keys, two scroll directions, call and end.
- **M, service identity:** Nokia, *NSM-3 System Module RM7L*, issue 1,
  December 1999 ([schematic preview, Elektrotanya](https://elektrotanya.com/nokia_8210_nsm-3.pdf/download.html)).
  Copyright Nokia, all rights reserved. The examined first sheet identifies
  NSM-3; it is an electrical diagram, not a dimensioned front elevation.
  No mechanical dimensions are attributed to it.
- **M, near-frontal proportions:** [Mobile Phone Museum, Nokia 8210](https://www.mobilephonemuseum.com/phone-detail/nokia-8210),
  [front photograph](https://static-mpm-optimized.s3.eu-west-2.amazonaws.com/2588dd3d-13a0-404f-b299-d19c13b01d2b_large.png).
  Photographer not named; no open licence stated, all rights reserved.
  I saw the blue lower cover, black upper window, narrow pale silver U-shaped
  border, patterned speaker holes, pointed selection keys, a black scroll
  rocker and a silver call/end crescent. The number keys are individual
  asymmetric ovals, with the outer columns tilted towards the centre.
- **H, blue finish and front arrangement:** [The Nokia Collection, Nokia 8210](https://nokiacollection.com/phone/nokia-8210/),
  [front photograph](https://nokiacollection.com/img/phones/nokia-8210/15429-1200.webp).
  Photos credited to The Nokia Collection, CC-BY-4.0 as stated on the page.
  This second photograph is oblique and has Orange/8210e branding at the
  bottom. That branding is not in this generic 8210 skin; it is used only
  to cross-check the common blue cover, keys and material colours.
- **M, external dimensions:** [GSMArena, 8210 specifications](https://www.gsmarena.com/nokia_8210-19.php):
  101.5 × 44.5 × 17.4 mm. Copyright GSMArena, no open licence stated.

References were viewed and measured, never traced. No source pictures, Nokia
schematics, firmware or phone software are distributed. The wordmark is the
same public-domain source already used by Nemu's `nhm5.svg`; Nokia retains its
trademark. Key legends are outlined Noto Sans Medium (OFL-1.1), not
lettering extracted from a source image. Rendering needs no fonts.

## Geometry and controls

10 units = 1 mm. `viewBox="0 0 445 1015"` is the 44.5 × 101.5 mm shell.
Its sides bow out towards the middle, narrow gently towards the top and
finish in broad rounded lower corners. There is no grey outline around the
blue body. The silver border curves continuously into the call/end V.
Power has a separate invisible top-edge touch region, with no protrusion.
Only the side volume buttons have an exaggerated front projection for touch.
No key or named live geometry has a transform.

`screen` is `[70, 252, 305, 220]`, for the 84 × 48 display. Its slightly
arched glass and shallow wave at the bottom are preserved by `screen_frame`.
The physical window size, dot aspect and inactive margins are **I**: no lit,
straight-on reference establishes them. The skin does not invent a new
emulator dot configuration to hide that uncertainty.

Each `key_*` starts with its invisible touch rectangle. Navigation artwork
sits in `navi`; numeric artwork fits inside its key region. The keys are not
a five-way D-pad: there are no left, right or centre controls.

| Key | Touch rectangle `[x, y, width, height]` |
| --- | --- |
| `power` | `[150, 0, 145, 30]` |
| `volume_up` | `[0, 170, 26, 60]` |
| `volume_down` | `[0, 234, 26, 60]` |
| `soft_left`, `soft_right` | `[76, 469, 100, 77]`, `[269, 469, 100, 77]` |
| `up`, `down` | `[179, 486, 87, 72]`, `[176, 576, 93, 55]` |
| `call`, `end` | `[64, 565, 106, 76]`, `[275, 565, 106, 76]` |
| `1`, `2`, `3` | `[26, 655, 126, 60]`, `[159.5, 661, 126, 60]`, `[293, 655, 126, 60]` |
| `4`, `5`, `6` | `[25, 718, 126, 60]`, `[159.5, 724, 126, 60]`, `[294, 718, 126, 60]` |
| `7`, `8`, `9` | `[27, 780, 126, 60]`, `[159.5, 787, 126, 60]`, `[292, 780, 126, 60]` |
| `star`, `0`, `hash` | `[31, 841, 126, 60]`, `[159.5, 849, 126, 60]`, `[288, 841, 126, 60]` |

The 21 names agree with the NSM-3 profile's control contract, including
separate power and volume buttons. Touch regions do not overlap; gaps are
intentional. The outer front edges remain free except at the actual side keys.

## Colours and states

All colour samples are **I**, chosen by eye, not calibrated paint values.

| Part | Colour |
| --- | --- |
| Blue cover | `#4855a5` at centre, `#26316c` at edges |
| Black window | `#292c32` |
| Nearly white silver border | `#fafbf5` to `#e8e9df`, soft inner shadow |
| Silver keys | `#f2f1e7` to `#a8aaa4` |
| Scroll and selection keys | `#424448` to `#080b10` |
| Numeric print | `#1d2524` |
| Selection strokes | `#75b2bf` |
| Call / end print | `#74a58a` / `#b55e53` |
| Unlit LCD | `#899184` |
| Lit legends | `#88bf46`, inferred green illumination |

Pressed numeric keys receive a translucent dark face; navigation and side
keys darken towards their centres. The touch rectangles remain invisible.
`lit` contains numeric legends only, no shell, LCD or invented glowing rim.
No photograph here proves the strength or exact distribution of illumination.

## Render and review

```sh
app/shared/render-skin.sh docs/design/nsm3.svg eu.depau.nemu.nsm3-blue NSM-3 '8210 Blue' screen_frame OUTPUT
```

This produces idle, pressed, overlay, lit and `skin.json`. The build and
built-in picker registry name it `8210 Blue` for NSM-3. Until that model is
available, review these rendered sheets rather than applying the skin to a 3310.

The 900 and 300 px comparisons use a crop of the museum front, uniformly
scaled to the same height as the render. I saw the same long black window,
silver U-border, blue foot, tilted number columns and separate selection
keys. The final leaf keys are larger and tilted only 5° in the outer columns,
with rounded shoulders and close-set legends, reduced by 12% and centred with
even margins. The nearly white silver V narrows before the call/end keys.
Black selection wings meet one waisted rocker with equally wide upper and
lower halves. The drawing remains flatter
than the real moulded plastic, with more regular key relief and no wear.

## Uncertainties

- Exact blue and silver paint, and whether the museum cover is original.
- Mechanical depth, fine asymmetric key contours and scroll-rocker relief.
- Physical LCD pixel pitch and inactive glass margins; 84 × 48 is the frame,
  not a claim that all of the window is active.
- Exact key illumination; this skin uses a clearly marked green estimate.
- Front-visible size of the side volume buttons, deliberately enlarged for touch.
