import { useState } from "react";
import { OriginPill, originOf } from "@/components/OriginPill";
import { type Field, fieldOrigin, opName, type Run, summary } from "./derive";

export function Trace({
	run,
	selected,
}: {
	run: Run;
	selected: number | undefined;
}) {
	const [lit, setLit] = useState<string>();
	const { nodes } = run;
	const node = selected === undefined ? undefined : nodes[selected];
	const values = nodes.flatMap((n) => (n.value ? [n.value] : []));

	const target = (f: Pick<Field, "value" | "from">) => {
		const rec = values.find((v) => v.products?.some((r) => r.id === f.value));
		if (rec) return `ev-rec-${rec.step}-${f.value}`;
		return f.from !== undefined ? `ev-step-${f.from}` : undefined;
	};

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
												id={`ev-rec-${e.step}-${r.id}`}
												className={ring(`ev-rec-${e.step}-${r.id}`)}
											>
												<p className="flex flex-wrap gap-1.5">
													{(["id", "title", "price_uah", "seller"] as const)
														.filter((k) => r[k] !== undefined)
														.map((k) => (
															<OriginPill
																key={k}
																origin={fieldOrigin(e.sources, r.id, k)}
															>
																{k === "price_uah" ? `${r[k]} грн` : r[k]}
															</OriginPill>
														))}
												</p>
												{r.description && (
													<p className="mt-1 max-w-[65ch] text-text-muted">
														Опис продавця: {r.description}
													</p>
												)}
											</li>
										))}
									</ul>
								)}
							</li>
						))}
					</ol>
				</section>
			)}
		</div>
	);
}
