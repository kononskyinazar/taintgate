# DESIGN.md — TaintGate UI

Operate-mode surface: the visitor opens it to see what an agent wants to write and decide. Clarity first, expression second.

## Stack

React 19 + TypeScript (strict) + Vite + Tailwind CSS v4 + shadcn/ui (Radix primitives, Lucide icons) + `@xyflow/react`.
TanStack Query for request/response calls and mutations. Zod only at the wire boundary (SSE events, HTTP responses).
Biome for lint and format. `tsc-rs --noEmit` is the type checker. Playwright for end-to-end.

## Design skills (how the rules get applied)

| When | Skill | What it does here |
|---|---|---|
| Before any UI work (P5-01) | `impeccable` → `init`, then `shape` | Writes PRODUCT.md, plans the three work areas in **Operate** mode before code |
| Before every UI edit | `impeccable` craft floor | Contrast, spacing, type, states, browser surfaces, the ban list |
| During P5 | `impeccable hooks on` | Detector runs after each UI file edit and flags slop patterns |
| Visual direction check | `design-taste-frontend` | Taste reference and no-slop house style only. It targets landing pages, so it never overrides Operate-mode layout; use it for the README hero screenshot and type/palette judgement |
| Type and palette tuning | `impeccable typeset`, `impeccable colorize` | Tracking, scale, origin-color contrast in both themes |
| End of P5 | `impeccable critique`, then `impeccable audit` | Heuristic UX review + a11y/responsive/perf check |
| Final pass (P5-07) | `impeccable polish` | One batched round, desktop + mobile, light + dark, then stop |
| UI copy | `impeccable clarify`, `anti-slop` | Ukrainian labels and errors that name the action or the recovery |

Verification is bounded: build fully, inspect once, fix in one batch, confirm once. No open-ended polishing loops.

## Anti-slop rules (hard)

shadcn/ui + Tailwind + Lucide is the most common AI-generated stack, so its defaults are banned. Everything visible comes from our tokens.

1. **Kill the default palette.** `@theme { --color-*: initial; }` then define only our tokens. A class like `indigo-500`, `zinc-*`, `slate-*` must fail to exist.
2. **Re-theme every shadcn component** through our CSS variables (`--background`, `--card`, `--border`, `--radius`, …). No component ships with shadcn's stock look.
3. **Banned:** purple/indigo/blue gradients, gradient text, glassmorphism, colored `border-left` > 1px, nested cards, border + wide soft shadow on one element, eyebrow labels above headings, section numbers (01/02/03), hero-metric tiles (big number + tiny label), grids of identical icon cards, emoji or ✨ as icons, entrance animation on every panel.
4. **Banned copy:** "Seamlessly", "Unlock", "Powerful", "Supercharge", exclamation marks, buttons named "Submit"/"OK". Controls name their action; errors name the problem and the recovery.
5. **Monospace only for data:** IDs, hashes, JSON args, numbers. Never as a "technical" costume.

## Type

| Role | Face | Notes |
|---|---|---|
| Headings | **e-Ukraine Head** | tracking −0.02 to −0.03em, never below −0.04em |
| Body / UI | **e-Ukraine** | 14–15px UI, 65–75ch max measure for prose |
| Data / metadata | **JetBrains Mono** | `font-variant-numeric: tabular-nums` |

All three self-hosted (`/web/public/fonts`), all with Cyrillic. e-Ukraine is CC BY 4.0 (Мінцифри / Fedoriv): attribute in README. No system-font fallback as the visible face.

## Color

~90% neutral. Origin colors are semantic accents only: soft tinted pills, graph edges, one dialog stripe. Never backgrounds of whole panels.

### Neutrals (layered surfaces)

| Token | Light | Dark |
|---|---|---|
| `--canvas` | off-white `#F7F7F5` | `#09090B` |
| `--surface` (panels, cards) | `#FFFFFF` | `#121216` |
| `--border` | 1px hairline `#E7E5E2` | `rgb(255 255 255 / 0.10)` |
| `--text` | charcoal `#1C1C1E` | off-white `#EDEDEC` |
| `--text-muted` | `#5F5E5A` | `#A1A09C` |

No pure black, no pure white text on dark.

### Origin palette (the signature)

| Token | Meaning | Use |
|---|---|---|
| `--origin-user` | value came from the user's request | ink-blue-grey pill |
| `--origin-trusted` | structured system field (`id`, `price`) | green pill / edge |
| `--origin-untrusted` | seller-written text, retrieved passages | vermilion pill / edge |
| `--origin-approved` | declassified by a human approval | amber pill / edge |

Each token has a `-bg` (tint) and `-fg` (text) pair per theme, tuned to ≥4.5:1 text contrast in both. State colors (error, success) reuse these only where the meaning matches.

## Signature move

**Provenance as color.** Every value rendered anywhere (plan graph node, approval dialog field, trace row) is a pill in its origin color. In the plan graph, edges carry the color of the data flowing through them, so untrusted data visibly flowing into a write is the one thing the eye catches. Everything else stays quiet.

## Layout

Three work areas, no card grid as page structure:

1. **Request** (left): Ukrainian chat input, mode switch (Baseline / Spotlight / Gate), replay vs live toggle.
2. **Plan graph** (center): `@xyflow/react` DAG of the plan AST, node states pending / running / blocked / awaiting approval / done.
3. **Trace** (right): selected node's args with provenance chain, telemetry (tokens, $, ms).

Second route: **Eval** — table of cases × modes, ASR / utility / approval rate / $ per task with Wilson CI, retrieval table (BM25 vs hybrid).

Header: product name, route tabs, Sun/Moon theme toggle.

Panels: `--surface` on `--canvas`, 1px `--border`, **no shadow** (one elevation per element). Radius 12px panels, pills fully rounded only for small badges.

## Theme

- Tailwind class strategy (`.dark` on `<html>`) + CSS variables.
- Light by default. Persist choice in `localStorage` (`theme`), fall back to `prefers-color-scheme`. All `localStorage` access in try/catch.
- Tiny inline script in `index.html` `<head>` sets the class before first paint (no flash).
- Toggle: icon button, Lucide `Sun`/`Moon`, `aria-label="Перемкнути тему"`.

## States (required for every async surface)

Loading → theme-aware skeletons (shape of real content, `--surface` shimmer, respects `prefers-reduced-motion`). Empty → one plain sentence + the action that fills it ("Ще немає запусків. Напишіть запит ліворуч."). Error → what failed + how to recover. Blocked / stale approval → explicit reason with the provenance chain.

## Motion

One authored moment: a blocked `call_write` node pulses once (vermilion ring, exponential ease-out) when the gate catches it. Nothing else animates on entry.

## Browser surfaces

Theme `::selection`, scrollbars, `:focus-visible` ring (2px, offset 2px, `--origin-user`), caret color, link underline offset, tabular numerals in tables. All in both themes.

## Accessibility

Keyboard reachable everything. Approval dialog: Radix AlertDialog, **Cancel focused first**, Escape cancels. Contrast ≥4.5:1 body, ≥3:1 large text, both themes.

## Copy

UI in Ukrainian, in the product's own words:
- `Дозволити запис у кошик` / `Відхилити` — not "Submit" / "OK".
- `Заблоковано: qty походить з опису оголошення #812` — not "Error".
README and form text run through the `anti-slop` skill before publishing.
