# CLAUDE.md — mono intern (TaintGate)

Every agent and subagent in this repo follows these rules. No exceptions.

1. **Read `plan.md` → "Who writes code" and "Code rules" before touching code. Read `DESIGN.md` before touching `web/`.**
2. **Claude only.** Never use Codex, the codex provider, or the Claudex Loop for any code work: writing, review, or inspection.
3. **Minimal code.** Invoke `ponytail` (ultra) on every coding task. Smallest solution that meets the Acceptance Criteria. No wrappers, builders, config layers or "for later" abstractions around simple values.
4. **One task ID at a time.** Done = every AC met + its Verify command run + real output read and reported verbatim.
5. **Skills:** follow the skill table in `plan.md` (pstack + ponytail) and the design-skills table in `DESIGN.md` (impeccable, design-taste-frontend, anti-slop).
6. **Secrets:** API keys live only in `.env` (gitignored). Never print, log or commit them.
7. **Phase gates are hard stops.** Report to Nazar and wait for his go before the next phase.
8. **Git:** commit only when Nazar asks. No push without his explicit go.
