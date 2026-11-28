# Product

<!-- impeccable:product-schema 1 -->

Inferred from plan.md, DESIGN.md and KICKOFF.md without an interview. Correct anything wrong.

## Platform

web

## Users

A monobank reviewer reading a portfolio project for the AI internship application, and the shop operator the demo stands in for. They watch an LLM agent plan writes against a mock of monobank's MCP connector and decide whether each write may run.

## Product Purpose

TaintGate is a Rust gateway between an LLM agent and the MCP connector. Every value in the agent's plan carries its origin. A write argument derived from seller-written text cannot reach the tool without a human approval. Success means the reviewer sees, within seconds, which value is untrusted, why the write was blocked, and what approving it would do.

## Positioning

The guarantee is enforced by the type system, so bypassing approval does not compile. The UI shows provenance on every value instead of a single "flagged" warning.

## Operating Context

Desktop browser, demo and eval runs. Replay from recorded cassettes (cost 0) or live calls. Modes Baseline, Spotlight, Gate are compared side by side on the Eval route.

## Capabilities and Constraints

- Mock upstream only. No real connector, no mono name or logo in the UI.
- No auth, no checkout, no listing writes.
- UI copy in Ukrainian.

## Evidence on Hand

Recorded cassettes in `cassettes/`, eval output in `results/`. No testimonials or customer claims exist; do not invent them.

## Product Principles

1. Provenance is visible on every value, not summarized away.
2. A block names its reason and its provenance chain.
3. The human decides; the UI never pre-selects approval.

## Accessibility & Inclusion

WCAG AA contrast in both themes, full keyboard reach, Cancel focused first in the approval dialog.
