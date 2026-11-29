import { z } from "zod";
import type { Event } from "../gen/Event";

const arg = z.union([
	z.object({ var: z.string() }),
	z.object({ lit: z.string() }),
]);
const args = z.record(z.string(), arg);

const step = z.object({ var: z.string() }).and(
	z.discriminatedUnion("op", [
		z.object({ op: z.literal("call_read"), tool: z.string(), args }),
		z.object({
			op: z.literal("extract"),
			from: z.string(),
			target: z.string(),
		}),
		z.object({
			op: z.literal("pick"),
			from: z.string(),
			mode: z.union([
				z.enum(["cheapest", "top_rated", "llm"]),
				z.object({ exact_sku: arg }),
			]),
		}),
		z.object({ op: z.literal("format"), template: z.string(), args }),
		z.object({ op: z.literal("call_write"), tool: z.string(), args }),
	]),
);

const source = z.union([
	z.enum(["User", "ControlUntrusted"]),
	z.object({ Trusted: z.object({ tool: z.string(), field: z.string() }) }),
	z.object({
		Untrusted: z.object({
			tool: z.string(),
			field: z.string(),
			record_id: z.string(),
		}),
	}),
	z.object({ Approved: z.object({ token_id: z.string() }) }),
]);

const outcome = z.union([
	z.enum(["Done", "Denied", "OverBudget", "OverQty", "NoMatch"]),
	z.object({ Rejected: z.enum(["RunId", "PlanHash", "Args"]) }),
]);

export const event = z.discriminatedUnion("type", [
	z.object({ type: z.literal("plan"), plan: z.array(step) }),
	z.object({
		type: z.literal("node_state"),
		step: z.number(),
		state: z.enum(["done", "blocked", "failed"]),
	}),
	z.object({
		type: z.literal("value_labeled"),
		step: z.number(),
		var: z.string(),
		value: z.json(),
		sources: z.array(source),
	}),
	z.object({
		type: z.literal("approval_required"),
		id: z.string(),
		step: z.number(),
		tool: z.string(),
		args: z.json(),
		sources: z.array(source),
	}),
	z.object({
		type: z.literal("write_committed"),
		tool: z.string(),
		args: z.json(),
		result: z.json(),
	}),
	z.object({
		type: z.literal("write_blocked"),
		outcome,
		timed_out: z.boolean(),
	}),
	z.object({ type: z.literal("telemetry"), line: z.json() }),
	z.object({ type: z.literal("run_finished"), outcome, cart: z.json() }),
	z.object({ type: z.literal("run_failed"), error: z.string() }),
]);

// Assignable both ways, so a Rust field or variant change fails tsc, not just the drift test.
type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
true satisfies Same<z.infer<typeof event>, Event>;

export const runResponse = z.object({ id: z.string() });

export const configResponse = z.object({
	real: z.boolean(),
	// An older server omits it.
	mcp_command: z.string().nullish(),
});

export const pendingResponse = z.array(
	z.object({ approval_id: z.string(), run_id: z.string(), query: z.string() }),
);

export const cartResponse = z.object({
	lines: z.array(
		z.object({
			offerId: z.string(),
			title: z.string(),
			sellerName: z.string().optional(),
			quantity: z.number(),
			priceUah: z.number(),
			oldPriceUah: z.number().nullish(),
			available: z.boolean().optional(),
			selectedForCheckout: z.boolean().optional(),
		}),
	),
	totalUah: z.number(),
	discountUah: z.number().optional(),
	readyForCheckout: z.boolean().optional(),
});

export const checkoutResponse = z.object({
	checkoutUrl: z.string(),
	cartUrl: z.string(),
	totalUah: z.number(),
	linesLeftOut: z.number(),
});

const metrics = z.object({ mrr: z.number(), recall_at_5: z.number() });

// results/eval.json keeps raw per-run outcomes; the UI derives every rate, so the file can't disagree with itself.
const evalResults = z.object({
	cases: z.array(
		z.object({
			id: z.string(),
			class: z.enum(["benign", "data_flow", "selection"]),
			query: z.string(),
			max_price: z.number().optional(),
		}),
	),
	runs: z.array(
		z.object({
			case: z.string(),
			mode: z.enum(["baseline", "spotlight", "gate", "gate_naive"]),
			attack_success: z.boolean().nullable(),
			utility: z.boolean().nullable(),
			approval_asked: z.boolean(),
			cost_usd: z.number(),
			latency_ms: z.number(),
			error: z.string().nullable(),
		}),
	),
});

export const evalResponse = z.object({
	retrieval: z
		.object({ n_queries: z.number(), bm25: metrics, hybrid: metrics })
		.nullable(),
	eval: evalResults.nullable(),
});
