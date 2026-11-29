# Interface design

Subject: a careful expert looking after someone's files. The one object the app is known by is the **storage map**: rectangles whose area is the space they take. Everything around it stays quiet.

Sources applied: Hallmark's app-screen guidance (MIT), the frontend-design skill, the unslop writing rules (MIT) and a published data-visualisation palette.

## Data colour check

The eight data colours were run through a palette validator on 29 November 2026, against `#ffffff` and `#1a2127`:

| Check | Result |
|---|---|
| Neighbouring pairs in the fixed order | Passes in both themes. Three light colours are below 3:1 contrast with the panel, so they need labels. |
| Every possible pair | **Fails in both themes.** Orange and green are hard to separate with colour-vision deficiency, and orange and red are close for everyone. |

A treemap can put any two colours side by side, so colour alone is never enough here. Names appear on areas with room, the pointer shows a label, the legend lists sizes and the List view gives the same data as a table. Small unlabelled rectangles remain hard to tell apart by colour. Using fewer colours or adding patterns would fix that and has not been done.

## Tokens

All colours and fonts are declared in `app/src/app.css`. Components use the tokens only. The canvas reads the same custom properties, so both themes stay in step.

| Role | Light | Dark |
|---|---|---|
| Page | `#f3f5f6` | `#12171b` |
| Panel | `#ffffff` | `#1a2127` |
| Text | `#15222b` | `#e7edf1` |
| Quiet text | `#56656f` | `#9dabb5` |
| Rule | `#dbe2e6` | `#2b353d` |
| Accent (primary action, selection) | `#0b6a70` | `#5cc7cc` |

Data colours follow the thing they name, never its rank. Small groups of personal files share the neutral colour.

Type is the system face (Segoe UI Variable, falling back to Segoe UI), so nothing is downloaded. Sizes: 12, 13, 14, 16, 20, 26. Figures use tabular numerals.

## Rules

* Seven destinations in a left rail that collapses to icons on narrow windows.
* Tables and lists before cards. No card inside a card.
* Every loading view has loading, empty, error and full states.
* Motion shows a change of state: 140 ms for controls, 260 ms for map zoom. `prefers-reduced-motion` removes it.
* Buttons say what happens ("Move 14 files"), and the history uses the same words.
* Anything that removes files says where they go and whether they can come back.
