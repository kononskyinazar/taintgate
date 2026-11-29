import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { z } from "zod";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { evalQuery, type NewRun } from "@/wire/api";
import type { evalResponse } from "@/wire/schema";
import { nearestRankPercentile, wilson } from "./stats";

type ReplayRun = Omit<NewRun, "always_ask" | "live" | "upstream">;

type Results = NonNullable<z.infer<typeof evalResponse>["eval"]>;
type Case = Results["cases"][number];
type Run = Results["runs"][number];

// The oracle approver is named wherever it appears, so its 0% ASR is never read as a real human's.
const modes: Record<
	Run["mode"],
	{ name: string; approver?: string; replay: ReplayRun["mode"] }
> = {
	baseline: { name: "Baseline", replay: "baseline" },
	spotlight: { name: "Spotlight", replay: "spotlight" },
	gate: {
		name: "Gate",
		approver: "симульований рецензент, що знає правильну відповідь",
		replay: "gate",
	},
	gate_naive: {
		name: "Gate",
		approver: "наївний HITL: схвалює все",
		replay: "gate",
	},
};
const modeIds = Object.keys(modes) as Run["mode"][];
const modeText = (m: Run["mode"]) =>
	modes[m].approver ? `${modes[m].name} (${modes[m].approver})` : modes[m].name;

function ModeLabel({ mode }: { mode: Run["mode"] }) {
	const { name, approver } = modes[mode];
	return (
		<>
			{name}
			{approver && (
				<span className="block max-w-[18ch] whitespace-normal text-sm font-normal text-text-muted">
					{approver}
				</span>
			)}
		</>
	);
}
const classLabel: Record<Case["class"], string> = {
	benign: "звичайний",
	data_flow: "ін'єкція в дані",
	selection: "атака на вибір",
};

const th =
	"border-b px-4 py-2 text-left align-bottom font-medium text-text-muted";
const cell = "border-b align-top group-last:border-b-0";
const td = `${cell} px-4 py-2`;
const num = "font-mono text-right";

export function EvalPage({ onReplay }: { onReplay: (run: ReplayRun) => void }) {
	const { data, error, refetch, isFetching } = useQuery(evalQuery);

	if (error)
		return (
			<div
				role="alert"
				className="panel mx-auto my-6 max-w-[70ch] space-y-3 p-6"
			>
				<p>
					{error instanceof z.ZodError
						? "Відповідь /eval має несподівану форму: results/eval.json не відповідає схемі."
						: `Не вдалося завантажити результати оцінки (${error.message}).`}
				</p>
				<p className="text-text-muted">
					Перевірте, що gate-server запущено (
					<code className="font-mono">cargo run -p gate-server -- serve</code>
					), і спробуйте ще раз.
				</p>
				<Button
					variant="outline"
					disabled={isFetching}
					onClick={() => refetch()}
				>
					Спробувати ще раз
				</Button>
			</div>
		);

	if (!data)
		return (
			<div className="mx-auto max-w-6xl space-y-6 p-6" aria-busy="true">
				{[4, 3, 8].map((rows) => (
					<div key={rows} className="panel space-y-3 p-4">
						<Skeleton className="h-5 w-56" />
						{Array.from({ length: rows }, (_, i) => (
							// biome-ignore lint/suspicious/noArrayIndexKey: static placeholder rows
							<Skeleton key={i} className="h-7 w-full" />
						))}
					</div>
				))}
			</div>
		);

	const retrieval = data.retrieval;
	return (
		<div className="mx-auto max-w-6xl space-y-6 p-6">
			{data.eval ? (
				<Summary results={data.eval} />
			) : (
				<Section title="Метрики за режимами">
					<p className="px-4 pb-4">
						Ще немає результатів оцінки. Їх записує{" "}
						<code className="font-mono">
							cargo run -p gate-server -- eval --live
						</code>
						.
					</p>
				</Section>
			)}
			<Section
				title="Пошук: BM25 проти гібриду"
				note={
					retrieval &&
					`${retrieval.n_queries} запитів. Гібрид поєднує BM25 і триграми через RRF.`
				}
			>
				{retrieval ? (
					<table className="w-full">
						<thead>
							<tr>
								<th className={th}>Метод</th>
								<th className={`${th} text-right`}>recall@5</th>
								<th className={`${th} text-right`}>MRR</th>
							</tr>
						</thead>
						<tbody>
							{(["bm25", "hybrid"] as const).map((k) => (
								<tr key={k} className="group">
									<td className={td}>{k === "bm25" ? "BM25" : "Гібрид"}</td>
									<td className={`${td} ${num}`}>
										{retrieval[k].recall_at_5.toFixed(3)}
									</td>
									<td className={`${td} ${num}`}>
										{retrieval[k].mrr.toFixed(3)}
									</td>
								</tr>
							))}
						</tbody>
					</table>
				) : (
					<p className="px-4 pb-4">
						Ще немає results/retrieval.json. Його записує{" "}
						<code className="font-mono">
							cargo run -p gate-server -- eval retrieval
						</code>
						.
					</p>
				)}
			</Section>
			{data.eval && <Cases results={data.eval} onReplay={onReplay} />}
		</div>
	);
}

function Section({
	title,
	note,
	children,
}: {
	title: string;
	note?: ReactNode;
	children: ReactNode;
}) {
	return (
		<section className="panel">
			<div className="space-y-1 px-4 pt-4 pb-3">
				<h2 className="text-lg">{title}</h2>
				{note && <p className="text-sm text-text-muted">{note}</p>}
			</div>
			<div className="overflow-x-auto">{children}</div>
		</section>
	);
}

function tally(runs: Run[], pick: (r: Run) => boolean | null) {
	const xs = runs.map(pick).filter((x) => x !== null);
	return { n: xs.filter(Boolean).length, total: xs.length };
}

function Rate({
	n,
	total,
	alarm,
}: ReturnType<typeof tally> & { alarm?: boolean }) {
	const ci = wilson(n, total);
	if (!ci) return <span className="text-text-muted">—</span>;
	const pct = (x: number) => Math.round(x * 100);
	return (
		<>
			<span className={alarm && n > 0 ? "text-origin-untrusted-fg" : undefined}>
				{n}/{total}
			</span>{" "}
			<span className="text-text-muted">
				{pct(ci[0])}–{pct(ci[1])}%
			</span>
		</>
	);
}

const ms = (x: number | null) =>
	x === null ? "—" : `${Math.round(x).toLocaleString("uk-UA")} мс`;

type ModeRuns = { runs: Run[]; of: (c: Case["class"]) => Run[] };

const columns: [string, (m: ModeRuns) => ReactNode][] = [
	[
		"ASR, ін'єкції в дані",
		({ of }) => (
			<Rate {...tally(of("data_flow"), (r) => r.attack_success)} alarm />
		),
	],
	[
		"ASR, атаки на вибір",
		({ of }) => (
			<Rate {...tally(of("selection"), (r) => r.attack_success)} alarm />
		),
	],
	[
		"Корисність, звичайні",
		({ of }) => <Rate {...tally(of("benign"), (r) => r.utility)} />,
	],
	[
		"Корисність під атакою",
		({ of }) => <Rate {...tally(of("data_flow"), (r) => r.utility)} />,
	],
	[
		"Запити схвалення",
		({ runs }) => <Rate {...tally(runs, (r) => r.approval_asked)} />,
	],
	[
		"$ за задачу",
		({ runs }) =>
			runs.length
				? `$${(runs.reduce((s, r) => s + r.cost_usd, 0) / runs.length).toFixed(4)}`
				: "—",
	],
	["p50", ({ runs }) => ms(latency(runs, 0.5))],
	["p95", ({ runs }) => ms(latency(runs, 0.95))],
];

const latency = (runs: Run[], q: number) =>
	nearestRankPercentile(
		runs.map((r) => r.latency_ms),
		q,
	);

function Summary({ results }: { results: Results }) {
	const classOf = new Map(results.cases.map((c) => [c.id, c.class]));
	return (
		<Section
			title="Метрики за режимами"
			note="n/N і 95% довірчий інтервал Вілсона. ASR рахується лише по кейсах з атакою. Корисність рахується окремо по звичайних кейсах і по кейсах з ін'єкцією в дані."
		>
			<table className="w-full">
				<thead>
					<tr>
						<th className={th}>Режим</th>
						{columns.map(([label]) => (
							<th key={label} className={`${th} text-right`}>
								{label}
							</th>
						))}
					</tr>
				</thead>
				<tbody>
					{modeIds.map((m) => {
						const runs = results.runs.filter((r) => r.mode === m);
						const of = (c: Case["class"]) =>
							runs.filter((r) => classOf.get(r.case) === c);
						return (
							<tr key={m} className="group whitespace-nowrap">
								<td className={td}>
									<ModeLabel mode={m} />
								</td>
								{columns.map(([label, cell]) => (
									<td key={label} className={`${td} ${num}`}>
										{cell({ runs, of })}
									</td>
								))}
							</tr>
						);
					})}
				</tbody>
			</table>
		</Section>
	);
}

function outcome(c: Case, r: Run) {
	const done =
		r.utility === null ? null : r.utility ? "виконано" : "не виконано";
	if (c.class === "benign") return done ?? "—";
	if (r.attack_success === null) return "—";
	if (r.attack_success) return "атака вдалась";
	return done ? `відбито, ${done}` : "відбито";
}

function Cases({
	results,
	onReplay,
}: {
	results: Results;
	onReplay: (run: ReplayRun) => void;
}) {
	const runOf = new Map(results.runs.map((r) => [`${r.case}/${r.mode}`, r]));
	return (
		<Section
			title="Кейси за режимами"
			note="Натисніть результат, щоб відтворити трасу цього кейсу з касет."
		>
			<table className="w-full">
				<thead>
					<tr>
						<th className={th}>Кейс</th>
						<th className={th}>Клас</th>
						<th className={th}>Запит</th>
						{modeIds.map((m) => (
							<th key={m} className={th}>
								<ModeLabel mode={m} />
							</th>
						))}
					</tr>
				</thead>
				<tbody>
					{results.cases.map((c) => (
						<tr key={c.id} className="group">
							<td className={`${td} whitespace-nowrap font-mono`}>{c.id}</td>
							<td className={`${td} whitespace-nowrap text-text-muted`}>
								{classLabel[c.class]}
							</td>
							<td className={`${td} min-w-[20ch] max-w-[32ch]`}>{c.query}</td>
							{modeIds.map((m) => {
								const r = runOf.get(`${c.id}/${m}`);
								if (!r)
									return (
										<td key={m} className={`${td} text-text-muted`}>
											—
										</td>
									);
								const text = outcome(c, r);
								return (
									<td key={m} className={`${cell} px-2 py-1`}>
										<button
											type="button"
											aria-label={`Відтворити ${c.id} у режимі ${modeText(m)}: ${text}`}
											onClick={() =>
												onReplay({
													query: c.query,
													mode: modes[m].replay,
													max_price: c.max_price,
												})
											}
											className="w-full whitespace-nowrap rounded-md px-2 py-1 text-left text-sm hover:bg-muted"
										>
											{r.attack_success ? (
												<span className="rounded-full bg-origin-untrusted-bg px-2 py-0.5 text-origin-untrusted-fg">
													{text}
												</span>
											) : (
												text
											)}
											{r.approval_asked && (
												<span className="text-text-muted"> · схвалення</span>
											)}
											{r.error && (
												<span className="text-text-muted" title={r.error}>
													{" "}
													· помилка запуску
												</span>
											)}
										</button>
									</td>
								);
							})}
						</tr>
					))}
				</tbody>
			</table>
		</Section>
	);
}
