# DECISIONS.md

- **P0-04: `tsc-rs` is the only type checker.** `typescript` (`tsc -b`) was dropped from `web/`; `pnpm build` is `vite build` alone and CI runs `tsc-rs -p tsconfig.json --noEmit`. tsc-rs 0.8.0 checks the whole stack (shadcn, Radix, xyflow, TanStack) with no library replaced.
- **P0-03: `cn` instead of `clsx` + `tailwind-merge`.** The shadcn CLI generates components that import `cn` (shadcn-ui's own package) directly, so there is no `lib/utils.ts`.
- **P1-03: `Source::ControlUntrusted`** is how "control:untrusted" is spelled. An LLM `pick` adds it; it never counts as trusted.
- **P1-04: the token binds the tool too.** The hash covers `(tool, canonical args)`, beyond the AC's `{run_id, plan_hash, args}`, so an approval for one write tool can't declassify another.
- **P1-04: `Source::Approved` is audit trail, not trust.** `Labeled` is public, so anyone can write that label; `Trusted::try_from` refuses it and only a consumed `ApprovalToken` declassifies. Write results carry `Approved { token_id }` for provenance.
- **P1-04: minting is trusted to the server.** `approve` must be `pub` because gate-server mints the token in the human's click handler. The compile-time guarantee is that `call_write` needs `Trusted`, `Trusted` needs clean sources or a consumed token, and a token can't be forged from fields. Code that calls `approve` without a human is out of scope (README threat model).
- **P1-06: the interpreter (`interp.rs`) and its `World` trait.** plan.md lists an interpreter in gate-core but no task; P1-06's property needs one. `World` is the single I/O seam (reads, extractor, LLM pick, human approval, write) so gate-core stays pure and the proptest runs a fixture world.
- **P1-06: read results inherit the read's arg sources.** Otherwise an injected sku could fetch a record whose trusted `id` launders it.
- **P1-07: `max_price` is enforced at the write**, from the sku's price as read in this run; an unknown sku or price fails closed (`Outcome::OverBudget`), even if a human would approve. It is a per-item ceiling (ignores `qty`). Pick modes don't filter by price; `search_products` takes a `max_price` arg for that (P2-02).
