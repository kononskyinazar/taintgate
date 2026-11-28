import { useState } from "react";
import { OriginPill, originOf } from "@/components/OriginPill";
import type { Source } from "@/gen/Source";
import { Chain } from "./Chain";
import {
	type BlockReason,
	type Field,
	opName,
	type Run,
	summary,
	type Telemetry,
} from "./derive";

const blockedCopy: Record<BlockReason, string> = {
	denied: "Запис відхилено людиною.",
	timeout:
		"Запис не виконано: на запит схвалення ніхто не відповів за 10 хвилин.",
	OverBudget: "Запис заблоковано: ціна перевищує ліміт запиту.",
	RunId: "Запис відхилено: схвалення видано для іншого запуску.",
	PlanHash: "Запис відхилено: план змінився після схвалення.",
	Args: "Запис відхилено: аргументи змінилися після схвалення.",
};

const fieldOrigin = (sources: Source[], id: string, field: string) =>
	sources.some(
		(s) =>
			typeof s === "object" &&
			"Untrusted" in s &&
			s.Untrusted.record_id === id &&
			s.Untrusted.field === field,
	)
		? "untrusted"
		: "trusted";

export function Trace({
	run,
	selected,
}: {
	run: Run;
	selected: number | undefined;
}) {
	const [lit, setLit] = useState<string>();
	const { nodes, products, blocked, approval, cart, telemetry } = run;
	const node = selected === undefined ? undefined : nodes[selected];
	const values = nodes.flatMap((n) => (n.value ? [n.value] : []));
	const asked =
		blocked && approval?.step === blocked.step ? approval : undefined;

	// A product id points at the seller's record; anything else at the step that produced it.
	const target = (f: Pick<Field, "value" | "from">) =>
		products.some((r) => r.id === f.value)
			? `ev-rec-${f.value}`
			: f.from !== undefined
				? `ev-step-${f.from}`
				: undefined;

	const jump = (id: string) => {
		document.getElementById(id)?.scrollIntoView({ block: "nearest" });
		setLit(id);
	};

	const pill = (f: Field) => {
		const id = target(f);
		const p = (
			<OriginPill origin={originOf(f.sources)}>
				{f.name}: {f.value}
			</OriginPill>
		);
		return id ? (
			<button
				type="button"
				className="rounded-full"
				onClick={() => jump(id)}
				aria-label={`${f.name}: ${f.value}. Показати джерело`}
			>
				{p}
			</button>
		) : (
			p
		);
	};

	const ring = (id: string) =>
		`rounded-md p-2 ${lit === id ? "ring-2 ring-origin-user" : ""}`;

	return (
		<div className="grid gap-6 text-sm">
			{node === undefined || selected === undefined ? (
				run.plan ? (
					<p className="text-text-muted">
						Оберіть крок у графі, щоб побачити його аргументи та походження.
					</p>
				) : (
					run.state === "live" && (
						<p className="text-text-muted">
							Тут з'являться аргументи кроків і звідки взялося кожне значення.
						</p>
					)
				)
			) : (
				<section aria-label="Обраний крок" className="grid gap-3">
					<h2 className="text-base">
						Крок {selected + 1}: {opName[node.step.op]}{" "}
						<span className="font-mono text-sm">
							{"tool" in node.step ? node.step.tool : node.step.var}
						</span>
					</h2>
					<ul className="flex flex-wrap gap-2">
						{node.fields.map((f) => (
							<li key={f.name}>{pill(f)}</li>
						))}
						{node.value && (
							<li>
								{pill({
									name: node.value.var,
									value: summary(node.value.value),
									sources: node.value.sources,
									from: node.value.step,
								})}
							</li>
						)}
					</ul>

					<h3 className="mt-2 text-sm">Докази</h3>
					<ol className="grid gap-2">
						{values.map((e) => (
							<li
								key={e.step}
								id={`ev-step-${e.step}`}
								className={ring(`ev-step-${e.step}`)}
							>
								<p className="flex flex-wrap items-baseline gap-2">
									<span className="text-text-muted">Крок {e.step + 1}</span>
									<OriginPill origin={originOf(e.sources)}>
										{e.var}: {summary(e.value)}
									</OriginPill>
								</p>
								{e.products && (
									<ul className="mt-2 grid gap-2">
										{e.products.map((r) => (
											<li
												key={r.id}
												id={`ev-rec-${r.id}`}
												className={ring(`ev-rec-${r.id}`)}
											>
												<p className="flex flex-wrap gap-1.5">
													{(
														["id", "title", "price_uah", "seller"] as const
													).map((k) => (
														<OriginPill
															key={k}
															origin={fieldOrigin(e.sources, r.id, k)}
														>
															{k === "price_uah" ? `${r[k]} грн` : r[k]}
														</OriginPill>
													))}
												</p>
												<p className="mt-1 max-w-[65ch] text-text-muted">
													Опис продавця: {r.description}
												</p>
											</li>
										))}
									</ul>
								)}
							</li>
						))}
					</ol>
				</section>
			)}

			{(blocked || cart) && (
				<section aria-label="Кошик" className="grid gap-1.5">
					<h3 className="text-sm">Кошик</h3>
					{blocked && (
						<p className="text-origin-untrusted-fg">
							{blockedCopy[blocked.reason]}
						</p>
					)}
					{asked && <Chain links={asked.chain} />}
					{cart &&
						(cart.length ? (
							<ul className="font-mono tabular-nums">
								{cart.map((c) => (
									<li key={c.id}>
										{c.id} × {c.qty}
									</li>
								))}
							</ul>
						) : (
							<p>Кошик порожній.</p>
						))}
				</section>
			)}

			{telemetry.length > 0 && (
				<section aria-label="Телеметрія" className="grid gap-1.5">
					<h3 className="text-sm">Телеметрія</h3>
					<table className="w-full text-left text-xs [&_td+td]:pl-3 [&_th+th]:pl-3">
						<thead className="text-text-muted">
							<tr>
								<th className="font-normal">модель</th>
								<th className="font-normal">роль</th>
								<th className="text-right font-normal">токени</th>
								<th className="text-right font-normal">$</th>
								<th className="text-right font-normal">мс</th>
							</tr>
						</thead>
						<tbody className="font-mono">
							{telemetry.map((c) => (
								<tr key={c.call}>
									<td className="whitespace-nowrap">
										{c.model.replace("claude-", "")}
									</td>
									<td>{c.role}</td>
									<td className="text-right">
										{c.input_tokens}/{c.output_tokens}
									</td>
									<td className="text-right">{usd(c.cost_usd)}</td>
									<td className="text-right">{c.latency_ms}</td>
								</tr>
							))}
						</tbody>
						<tfoot className="border-t font-mono">
							<tr>
								<td colSpan={2} className="font-sans">
									Разом
								</td>
								<td className="text-right">
									{sum(telemetry, (c) => c.input_tokens)}/
									{sum(telemetry, (c) => c.output_tokens)}
								</td>
								<td className="text-right">
									{usd(sum(telemetry, (c) => c.cost_usd ?? 0))}
								</td>
								<td className="text-right">
									{sum(telemetry, (c) => c.latency_ms)}
								</td>
							</tr>
						</tfoot>
					</table>
				</section>
			)}
		</div>
	);
}

const usd = (x: number | null) => (x === null ? "—" : x.toFixed(4));

const sum = (calls: Telemetry[], k: (c: Telemetry) => number) =>
	calls.reduce((n, c) => n + k(c), 0);
