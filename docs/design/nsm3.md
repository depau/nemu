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
trademark. Key legends are outlined Liberation Sans Regular (OFL-1.1), not
lettering extracted from a source image. Rendering needs no fonts.

## Geometry and controls

10 units = 1 mm. `viewBox="0 0 445 1029"` includes a 445 × 1015 shell and
14 units above it for the top power key. The front projection of power and
side volume buttons is exaggerated for touch; the real side faces are not
visible in a straight front view. No key or named live geometry has a
transform, except `nokia`.

`screen` is `[70, 266, 305, 220]`, for the 84 × 48 display. Its slightly
arched glass and shallow point at the bottom are preserved by `screen_frame`.
The physical window size, dot aspect and inactive margins are **I**: no lit,
straight-on reference establishes them. The skin does not invent a new
emulator dot configuration to hide that uncertainty.

Each `key_*` starts with its invisible touch rectangle. Navigation artwork
sits in `navi`; numeric artwork fits inside its key region. The keys are not
a five-way D-pad: there are no left, right or centre controls.

| Key | Touch rectangle `[x, y, width, height]` |
| --- | --- |
| `power` | `[150, 0, 145, 30]` |
| `volume_up` | `[0, 184, 26, 60]` |
| `volume_down` | `[0, 248, 26, 60]` |
| `soft_left`, `soft_right` | `[78, 497, 91, 74]`, `[276, 497, 91, 74]` |
| `up`, `down` | `[170, 530, 105, 54]`, `[173, 602, 99, 53]` |
| `call`, `end` | `[64, 579, 106, 76]`, `[275, 579, 106, 76]` |
| `1`, `2`, `3` | `[33, 669, 112, 60]`, `[166.5, 675, 112, 60]`, `[300, 669, 112, 60]` |
| `4`, `5`, `6` | `[32, 732, 112, 60]`, `[166.5, 738, 112, 60]`, `[301, 732, 112, 60]` |
| `7`, `8`, `9` | `[34, 794, 112, 60]`, `[166.5, 801, 112, 60]`, `[299, 794, 112, 60]` |
| `star`, `0`, `hash` | `[38, 855, 112, 60]`, `[166.5, 863, 112, 60]`, `[295, 855, 112, 60]` |

The 21 names agree with the NSM-3 profile's control contract, including
separate power and volume buttons. Touch regions do not overlap; gaps are
intentional. The outer front edges remain free except at the actual side keys.

## Colours and states

All colour samples are **I**, chosen by eye, not calibrated paint values.

| Part | Colour |
| --- | --- |
| Blue cover | `#4855a5` at centre, `#26316c` at edges |
| Black window | `#292c32` |
| Silver border and keys | `#f2f1e7` to `#a8aaa4` |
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

This produces idle, pressed, overlay, lit and `skin.json`. When NSM-3 is not
registered in the app, review these rendered sheets rather than applying the
skin to a 3310. Package name: `8210 Blue`.

The 900 and 300 px comparisons use a crop of the museum front, uniformly
scaled to the same height as the render. I saw the same long black window,
silver U-border, blue foot, tilted number columns and separate selection
keys. Iteration removed an overly narrow bezel and corrected the key curves
and slant of the legends. The drawing remains flatter than the real moulded
plastic, with a more regular scroll rocker and no wear.

## Uncertainties

- Exact blue and silver paint, and whether the museum cover is original.
- Mechanical depth, fine asymmetric key contours and scroll-rocker relief.
- Physical LCD pixel pitch and inactive glass margins; 84 × 48 is the frame,
  not a claim that all of the window is active.
- Exact key illumination; this skin uses a clearly marked green estimate.
- Front-visible size of top and side buttons, deliberately enlarged for touch.
