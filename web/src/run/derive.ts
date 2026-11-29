import { z } from "zod";
import { type Origin, originOf } from "@/components/OriginPill";
import type { Arg } from "@/gen/Arg";
import type { PickMode } from "@/gen/PickMode";
import type { Source } from "@/gen/Source";
import type { Step } from "@/gen/Step";
import type { JsonValue } from "@/gen/serde_json/JsonValue";
import type { RunEvent } from "@/wire/api";

const product = z.object({
	id: z.string(),
	title: z.string(),
	price_uah: z.number(),
	description: z.string().optional(),
	seller: z.string().optional(),
	priceIsFrom: z.boolean().nullish(),
	rating: z.number().nullish(),
	ratingCount: z.number().nullish(),
	photoUrl: z.string().nullish(),
	productUrl: z.string().nullish(),
});
const telemetryLine = z.object({
	model: z.string(),
	role: z.string(),
	input_tokens: z.number(),
	output_tokens: z.number(),
	cost_usd: z.number().nullable(),
	latency_ms: z.number(),
});
const cartBody = z.object({
	cart: z.array(z.object({ id: z.string(), qty: z.number() })),
});
const writeArgs = z.object({
	sku: z.string(),
	qty: z.union([z.string(), z.number()]).optional(),
});

// Mirrors add_to_cart's qty schema: integer, minimum 1, required.
export function parseQty(raw?: string | number) {
	const n = Number(raw);
	const exact = typeof raw === "number" || String(n) === raw;
	return Number.isSafeInteger(n) && n >= 1 && exact ? n : undefined;
}

export type Product = z.infer<typeof product>;
export type Telemetry = z.infer<typeof telemetryLine> & { call: number };
type Labeled = {
	step: number;
	var: string;
	value: JsonValue;
	sources: Source[];
	products?: Product[];
};
export type Field = {
	name: string;
	value: string;
	sources: Source[];
	/** Step whose labeled value is this field's evidence; literals have none. */
	from?: number;
};
export type NodeStatus =
	| "pending"
	| "running"
	| "blocked"
	| "awaiting"
	| "done"
	| "failed"
	| "skipped";
export type GraphNode = {
	step: Step;
	status: NodeStatus;
	value?: Labeled;
	fields: Field[];
};
type GraphEdge = { from: number; to: number; origin?: Origin };
export type Link = {
	key: string;
	label: string;
	detail: string;
	value: string;
	origin: Origin;
};
export type BlockReason =
	| "denied"
	| "timeout"
	| "OverBudget"
	| "OverQty"
	| "RunId"
	| "PlanHash"
	| "Args";
type Asked = Omit<Approval, "item" | "fields" | "chain" | "quote">;
export type Approval = {
	id: string;
	step: number;
	tool: string;
	args: z.infer<typeof writeArgs>;
	sources: Source[];
	pending: boolean;
	item?: Product;
	fields: Field[];
	chain: Link[];
	quote: string | null;
};

const plural = new Intl.PluralRules("uk");
const count = (
	n: number,
	forms: Partial<Record<Intl.LDMLPluralRule, string>> & { other: string },
) => `${n} ${forms[plural.select(n)] ?? forms.other}`;

export function summary(v: unknown, max = Number.POSITIVE_INFINITY) {
	const text = Array.isArray(v)
		? count(v.length, {
				one: "товар",
				few: "товари",
				many: "товарів",
				other: "товару",
			})
		: typeof v === "string"
			? v
			: JSON.stringify(v);
	return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

export const fieldOrigin = (sources: Source[], id: string, field: string) =>
	sources.some(
		(s) => typeof s === "object" && "Trusted" in s && s.Trusted.field === field,
	) &&
	!sources.some(
		(s) =>
			typeof s === "object" &&
			"Untrusted" in s &&
			s.Untrusted.record_id === id &&
			s.Untrusted.field === field,
	)
		? "trusted"
		: "untrusted";

const seller = (sources: Source[]) =>
	sources.flatMap((s) =>
		typeof s === "object" && "Untrusted" in s ? [s.Untrusted] : [],
	);

/** The seller text that steered a write: its own untrusted refs, or the picked record's when an LLM chose it. */
export function sellerQuote(
	write: Source[],
	read: Source[],
	rows: Product[],
	sku: string,
) {
	const direct = seller(write);
	const refs = direct.length
		? direct
		: write.includes("ControlUntrusted")
			? seller(read).filter((u) => u.record_id === sku)
			: [];
	for (const field of ["description", "title"] as const)
		for (const u of refs) {
			const text = rows.find((r) => r.id === u.record_id)?.[field];
			if (u.field === field && text) return summary(text, 120);
		}
	return null;
}

const argName: Record<string, string> = {
	sku: "артикул товару",
	qty: "кількість",
};

/** Why the gate asked, in one plain sentence; the seller's own words stay behind «Деталі». */
export function approvalWhy({
	sources,
	fields,
}: Pick<Approval, "sources" | "fields">) {
	if (sources.includes("ControlUntrusted"))
		return "Цей товар обрала модель, яка читала описи продавців. Ці описи ніхто не перевіряв.";
	if (originOf(sources) !== "untrusted")
		return "Ви просили питати перед кожним додаванням.";
	const names = fields
		.filter((f) => originOf(f.sources) === "untrusted")
		.map((f) => argName[f.name] ?? f.name)
		.join(" і ");
	return names
		? `${names[0].toUpperCase()}${names.slice(1)} взято з тексту продавця.`
		: "Запис залежить від тексту продавця.";
}

export function pickCoverage(
	mode: PickMode,
	seen: number,
	readArgs: Record<string, Arg>,
	sku: string,
) {
	if (mode === "llm")
		return "ізольованою моделлю за текстом продавця, тому запис потребує вашого схвалення";
	if (typeof mode === "object") return `товар з артикулом ${sku}`;
	const min = readArgs.minRatingOutOf5;
	return [
		mode === "cheapest" ? "найдешевший" : "з найвищим рейтингом",
		`серед перших ${count(seen, { one: "результату", other: "результатів" })}`,
		...(min && "lit" in min ? [`з рейтингом від ${min.lit}`] : []),
	].join(" ");
}

export const opName = {
	call_read: "читання",
	extract: "витяг",
	pick: "вибір",
	format: "формат",
	call_write: "запис",
};

function inputs(step: Step): [string, Arg][] {
	switch (step.op) {
		case "call_read":
		case "format":
		case "call_write":
			return Object.entries(step.args);
		case "extract":
			return [["from", { var: step.from }]];
		case "pick":
			return typeof step.mode === "object"
				? [
						["from", { var: step.from }],
						["exact_sku", step.mode.exact_sku],
					]
				: [["from", { var: step.from }]];
	}
}

const producer = (plan: Step[], to: number, name: string) =>
	plan.findLastIndex((s, i) => i < to && s.var === name);

export function deriveRun(events: RunEvent[]) {
	let plan: Step[] | undefined;
	const status: NodeStatus[] = [];
	const values: Labeled[] = [];
	const telemetry: Telemetry[] = [];
	let asked: Asked | undefined;
	let blocked: { reason: BlockReason; step?: number } | undefined;
	let cart: z.infer<typeof cartBody>["cart"] | undefined;
	let failure: string | undefined;
	let state: "live" | "finished" | "failed" = "live";
	let noMatch = false;
	const settle = () => {
		if (asked) asked.pending = false;
	};
	for (const e of events) {
		switch (e.type) {
			case "plan":
				plan = e.plan;
				break;
			case "node_state":
				status[e.step] = e.state;
				if (e.state === "blocked" && blocked) blocked.step = e.step;
				break;
			case "value_labeled": {
				const rows = z.array(product).safeParse(e.value);
				values[e.step] = {
					...e,
					products: rows.success ? rows.data : undefined,
				};
				break;
			}
			case "approval_required":
				status[e.step] = "awaiting";
				asked = {
					id: e.id,
					step: e.step,
					tool: e.tool,
					args: writeArgs.parse(e.args),
					sources: e.sources,
					pending: true,
				};
				break;
			case "write_blocked":
				settle();
				blocked = {
					reason:
						typeof e.outcome === "object"
							? e.outcome.Rejected
							: e.timed_out
								? "timeout"
								: e.outcome === "OverBudget" || e.outcome === "OverQty"
									? e.outcome
									: "denied",
				};
				break;
			case "write_committed":
				settle();
				cart = cartBody.parse(e.result).cart;
				break;
			case "telemetry":
				telemetry.push({
					...telemetryLine.parse(e.line),
					call: telemetry.length,
				});
				break;
			case "run_finished":
				settle();
				state = "finished";
				noMatch = e.outcome === "NoMatch";
				cart = cartBody.parse(e.cart).cart;
				break;
			case "run_failed":
				settle();
				state = "failed";
				failure = e.error;
				break;
			default:
				e satisfies never;
		}
	}

	const steps = plan ?? [];
	const products = values.flatMap((v) => v?.products ?? []);
	const field = (to: number, [name, a]: [string, Arg]): Field => {
		if ("lit" in a) return { name, value: a.lit, sources: ["User"] };
		const v = values[producer(steps, to, a.var)];
		return {
			name,
			value: v ? summary(v.value) : a.var,
			sources: v?.sources ?? [],
			from: v?.step,
		};
	};
	const current =
		(state === "live" && !blocked) || noMatch
			? steps.findIndex((_, i) => status[i] !== "done")
			: -1;
	// NoMatch stops at a read that came back empty or a pick that chose none: that step ran, the rest never will.
	const rest = noMatch ? "skipped" : "pending";
	const nodes: GraphNode[] = steps.map((step, i) => ({
		step,
		status:
			status[i] ?? (i === current ? (noMatch ? "done" : "running") : rest),
		value: values[i],
		fields: inputs(step).map((input) => field(i, input)),
	}));
	const edges: GraphEdge[] = steps.flatMap((step, to) =>
		inputs(step).flatMap(([, a]) => {
			const from = "var" in a ? producer(steps, to, a.var) : -1;
			if (from < 0) return [];
			const v = values[from];
			return [{ from, to, origin: v && originOf(v.sources) }];
		}),
	);

	function chain(a: Asked): Link[] {
		const ancestors = new Set<number>();
		const walk = (to: number) => {
			for (const e of edges)
				if (e.to === to && !ancestors.has(e.from)) {
					ancestors.add(e.from);
					walk(e.from);
				}
		};
		walk(a.step);
		const order = [...ancestors].sort((x, y) => x - y);
		const terms = order.flatMap((i) => {
			const s = steps[i];
			const q =
				s.op === "call_read" && s.tool === "search_products" && s.args.query;
			return q && "lit" in q ? [q.lit] : [];
		});
		return [
			...(terms.length
				? [
						{
							key: "terms",
							label: "слова пошуку",
							detail: "від планувальника",
							value: terms.join(" "),
							origin: "user" as const,
						},
					]
				: []),
			...order.flatMap((i): Link[] => {
				const s = steps[i];
				const v = values[i];
				if (!v) return [];
				return [
					{
						key: String(i),
						label: opName[s.op],
						detail:
							"tool" in s
								? s.tool
								: s.op === "pick"
									? s.mode === "llm"
										? "моделлю"
										: summary(s.mode)
									: "",
						value: summary(v.value),
						origin: originOf(v.sources),
					},
				];
			}),
			{
				key: "write",
				label: "запис",
				detail: a.tool,
				value: Object.entries(a.args)
					.map(([k, v]) => `${k} ${summary(v)}`)
					.join(", "),
				origin: originOf(a.sources),
			},
		];
	}

	const pickAt = steps.findLastIndex((s) => s.op === "pick");
	const pick = steps[pickAt];
	const from =
		pick?.op === "pick"
			? producer(steps, pickAt, pick.from)
			: values.findLastIndex((v) => v?.products);
	const seen = values[from]?.products;
	const read = steps[from];
	const picked = values[pickAt]?.value;
	const results = seen && {
		rows: seen,
		sources: values[from].sources,
		picked: typeof picked === "string" ? picked : undefined,
		coverage:
			pick?.op === "pick" && typeof picked === "string"
				? pickCoverage(
						pick.mode,
						seen.length,
						read?.op === "call_read" ? read.args : {},
						picked,
					)
				: undefined,
	};

	const approval: Approval | undefined = asked && {
		...asked,
		item: products.find((p) => p.id === asked?.args.sku),
		fields: nodes[asked.step]?.fields ?? [],
		chain: chain(asked),
		quote: sellerQuote(
			asked.sources,
			results?.sources ?? [],
			products,
			asked.args.sku,
		),
	};
	return {
		plan,
		nodes,
		edges,
		results,
		approval,
		blocked,
		cart: cart?.map((c) => ({
			...c,
			item: products.find((p) => p.id === c.id),
		})),
		failure,
		telemetry,
		state,
		noMatch,
	};
}

export type Run = ReturnType<typeof deriveRun>;

export type Protection = {
	kind: "Надіслано на схвалення" | "Заблоковано";
	product?: string;
	reason: string;
	outcome: string;
};

const stopCopy: Record<BlockReason, string> = {
	denied: "Відхилено",
	timeout: "Не виконано: ніхто не відповів за 10 хвилин",
	RunId: "Заблоковано: схвалення видано для іншого запуску",
	PlanHash: "Заблоковано: план змінився після схвалення",
	Args: "Заблоковано: аргументи змінилися після схвалення",
	OverBudget: "Ціна перевищує ліміт запиту.",
	OverQty: "Кількість перевищує ваш ліміт на один товар.",
};

/** What the gate sent to a human or stopped in this run. The gate checks budget and qty before asking, so those never follow an approval. */
export function protections({
	approval: a,
	blocked,
	nodes,
	results,
	state,
}: Run): Protection[] {
	if (a)
		return [
			{
				kind: "Надіслано на схвалення",
				product: a.item?.title ?? a.args.sku,
				reason: approvalWhy(a),
				outcome: blocked
					? stopCopy[blocked.reason]
					: nodes[a.step]?.status === "done"
						? "Схвалено"
						: state === "failed"
							? "Не виконано"
							: "Чекає рішення",
			},
		];
	if (!blocked) return [];
	const sku =
		blocked.step === undefined
			? undefined
			: nodes[blocked.step]?.fields.find((f) => f.name === "sku")?.value;
	return [
		{
			kind: "Заблоковано",
			product: results?.rows.find((r) => r.id === sku)?.title ?? sku,
			reason: stopCopy[blocked.reason],
			outcome: "Заблоковано",
		},
	];
}
