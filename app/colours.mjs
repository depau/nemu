// Makes the two schemes in shared/src/commonMain/kotlin/eu/depau/nemu/Theme.kt with Material's own algorithm, from the
// colours of the website. Only for when those change:
//   npm i --prefix /tmp/mcu @material/material-color-utilities@0.4.0 && cp colours.mjs /tmp/mcu && bun /tmp/mcu/colours.mjs
import { argbFromHex, DynamicScheme, Hct, hexFromArgb, MaterialDynamicColors as Roles, TonalPalette, Variant } from "@material/material-color-utilities";

const key = (hex) => Hct.fromInt(argbFromHex(hex));
const forest = key("#0f7a4d"), pink = key("#f5b8d2"), bark = key("#6d3620");
// Pink and brown are as strong as on the website. Green has the strength that Material gives a main colour, which makes its
// light tones more like the mint there; the greys have a little of it.
const roles = ["primary", "onPrimary", "primaryContainer", "onPrimaryContainer", "inversePrimary", "secondary", "onSecondary", "secondaryContainer",
  "onSecondaryContainer", "tertiary", "onTertiary", "tertiaryContainer", "onTertiaryContainer", "background", "onBackground", "surface", "onSurface",
  "surfaceVariant", "onSurfaceVariant", "surfaceTint", "inverseSurface", "inverseOnSurface", "error", "onError", "errorContainer", "onErrorContainer",
  "outline", "outlineVariant", "scrim", "surfaceBright", "surfaceContainer", "surfaceContainerHigh", "surfaceContainerHighest", "surfaceContainerLow",
  "surfaceContainerLowest", "surfaceDim", "primaryFixed", "primaryFixedDim", "onPrimaryFixed", "onPrimaryFixedVariant", "secondaryFixed",
  "secondaryFixedDim", "onSecondaryFixed", "onSecondaryFixedVariant", "tertiaryFixed", "tertiaryFixedDim", "onTertiaryFixed", "onTertiaryFixedVariant"];

// The one exception: the light green on a light page is the mint of the website itself.
const own = { light: { primaryContainer: "#c9f2d5" }, dark: {} };

for (const [name, isDark] of [["light", false], ["dark", true]]) {
  const scheme = new DynamicScheme({
    sourceColorHct: forest, variant: Variant.TONAL_SPOT, contrastLevel: 0, isDark, specVersion: "2021",
    primaryPalette: TonalPalette.fromHueAndChroma(forest.hue, 36), secondaryPalette: TonalPalette.fromHct(pink), tertiaryPalette: TonalPalette.fromHct(bark),
    neutralPalette: TonalPalette.fromHueAndChroma(forest.hue, 4), neutralVariantPalette: TonalPalette.fromHueAndChroma(forest.hue, 8),
  });
  console.log(`internal val ${name}Colours = ${name}ColorScheme(`);
  for (const role of roles) console.log(`    ${role} = Color(0xFF${(own[name][role] ?? hexFromArgb(Roles[role].getArgb(scheme))).slice(1).toUpperCase()}),`);
  console.log(")");
}
