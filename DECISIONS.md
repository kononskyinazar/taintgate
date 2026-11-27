# DECISIONS.md

- **P0-04: `tsc-rs` is the only type checker.** `typescript` (`tsc -b`) was dropped from `web/`; `pnpm build` is `vite build` alone and CI runs `tsc-rs -p tsconfig.json --noEmit`. tsc-rs 0.8.0 checks the whole stack (shadcn, Radix, xyflow, TanStack) with no library replaced.
- **P0-03: `cn` instead of `clsx` + `tailwind-merge`.** The shadcn CLI generates components that import `cn` (shadcn-ui's own package) directly, so there is no `lib/utils.ts`.
