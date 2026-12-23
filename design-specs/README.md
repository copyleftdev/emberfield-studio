# Emberfield · Brand Asset Kit v0.1

Your data, in focus.

Independent Cloud Firestore workspace. This kit turns the original layered mark from the Design Dossier v0.1 into portable brand assets. The brand is provisional; no affiliation with or endorsement by Google or Adobe is implied.

## Choose an asset

| Asset | Use |
|---|---|
| svg/emberfield-lockup-horizontal-dark.svg | Primary horizontal lockup with dark typography **on a light background** |
| svg/emberfield-lockup-horizontal-light.svg | Primary horizontal lockup with light typography **on a dark background** |
| svg/emberfield-lockup-stacked-*.svg | Stacked lockups for spacious sign-in or marketing surfaces |
| svg/emberfield-symbol-color.svg | Standalone symbol for workspace chrome and compact labels |
| svg/emberfield-symbol-mono-*.svg | Single-color mark for constrained reproduction |
| svg/emberfield-wordmark-*.svg | Typography-only wordmark |
| svg/emberfield-lockup-*-mono-*.svg | Complete one-color lockups |
| png/ | Transparent PNG raster equivalents at documented widths |
| app-icons/ | Rounded display tile, full-bleed maskable tile, SVG masters, 192/512/1024 px and 180 px Apple touch icon |
| favicons/ | SVG favicon, 16/32/48/64 px PNGs and multi-resolution ICO |
| preview/ | Reference board, both SVG and PNG |
| brand-tokens.json | Brand primitives for implementation |
| web-app-manifest.example.json | Example icon entries; adapt paths/app start URL to actual deployment |

**Naming:** “dark” and “light” refer to logo ink, not UI theme. Monochrome variants introduce intentional knockout gaps to preserve layers in one ink. App tiles use an opaque obsidian field; the rounded tile has transparent corners; full-bleed maskable assets are opaque squares.

## Logo construction

- Original 80 × 80 symbol viewBox; layered geometry visually spans x=11–69 and y=10–70. Each 58-unit diamond has a vertical 14-unit offset. Preserve the original shape, proportions, copper/ember layering and translucent side plane.
- Mark colors: Ember #F5A15C, burnt orange #DD7036, copper #A84321; translucent side plane #E77B3A at 24% opacity.
- Primary wordmark: lowercase, outlined Inter Bold; descriptor outlined Inter Regular in uppercase with deliberate tracking. All rendered SVG masters include outlines rather than font-dependent text. Font files are not redistributed.
- Clear space: at least approximately one quarter of the rendered symbol width on all sides, including any exterior padding. Existing asset bounds include internal breathing room; maintain spacing from adjacent content.
- Minimum **visible** symbol width 20 px in standard UI; favicon is a purpose-built exception. Minimum complete lockup width 132 px with descriptor omitted if it becomes illegible; use wordmark-only or symbol for very small contexts. Preserve aspect ratios and use appropriately contrasting backgrounds.
- Avoid recoloring outside provided palette, adding drop shadows, shearing, rotating, combining with the Google or Firebase logo as a single mark, or using the Emberfield symbol as the Google sign-in identity.

## Export

Vector masters have accessible title and description, no external resource references, and stable vector geometry. Use SVG first where appropriate. PNG filenames denote export width; horizontal assets are not square. App icons and favicon PNGs are square at their labeled sizes. PNG logo variants preserve alpha; full-bleed maskable icon is opaque. Favicon SVG or ICO can be deployed with a standard icon link.

Example:
```html
<link rel="icon" href="/favicons/favicon.svg" type="image/svg+xml">
<link rel="alternate icon" href="/favicons/favicon.ico">
<link rel="apple-touch-icon" href="/app-icons/apple-touch-icon-180.png">
```

## Open decisions

This is the existing proposed logo, not a new brand redesign. Inter was selected for the outlined wordmark to match the design dossier. Name/legal clearance and production brand acceptance remain open. Check icon legibility on target devices, platform-specific icon masking and trademark availability before release. The original Design Dossier v0.1 remains the canonical UX design specification.
