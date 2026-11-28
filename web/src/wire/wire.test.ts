import { expect, test } from "vitest";
import type { Event } from "../gen/Event";
import evalBody from "./fixtures/eval.json";
import runs from "./fixtures/events.json";
import run from "./fixtures/runs.json";
import { evalResponse, event, runResponse } from "./schema";

// A Record over the generated union, so a new Rust variant fails tsc until a fixture covers it.
const variants: Record<Event["type"], true> = {
	plan: true,
	node_state: true,
	value_labeled: true,
	approval_required: true,
	write_committed: true,
	write_blocked: true,
	telemetry: true,
	run_finished: true,
	run_failed: true,
};

const events = Object.values(runs).flat();

test("fixtures cover every event variant", () => {
	expect(new Set(events.map((e) => e.type))).toEqual(
		new Set(Object.keys(variants)),
	);
});

test("every Rust-produced event parses unchanged", () => {
	for (const e of events) expect(event.parse(e)).toEqual(e);
});

test("HTTP response bodies parse", () => {
	expect(runResponse.parse(run)).toEqual(run);
	expect(evalResponse.parse(evalBody).retrieval?.hybrid.mrr).toBeTypeOf(
		"number",
	);
});
