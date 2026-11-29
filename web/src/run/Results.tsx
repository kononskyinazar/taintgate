import { originLabel } from "@/components/OriginPill";
import type { Source } from "@/gen/Source";
import { fieldOrigin, type Product, type Run, summary } from "./derive";

const dot = {
	trusted: "bg-origin-trusted",
	untrusted: "bg-origin-untrusted",
};

function Mark({ origin }: { origin: keyof typeof dot }) {
	return (
		<span
			role="img"
			aria-label={originLabel[origin]}
			title={originLabel[origin]}
			className={`inline-block size-2 shrink-0 rounded-full ${dot[origin]}`}
		/>
	);
}

export const rowMark = (
	sources: Source[],
	r: Product,
	...fields: (keyof Product)[]
) => (
	<Mark
		origin={
			fields.every(
				(f) => r[f] == null || fieldOrigin(sources, r.id, f) === "trusted",
			)
				? "trusted"
				: "untrusted"
		}
	/>
);

export function Results({ results }: { results: NonNullable<Run["results"]> }) {
	const { rows, sources, picked, coverage } = results;
	const mark = (r: Product, ...fields: (keyof Product)[]) =>
		rowMark(sources, r, ...fields);
	const line = "flex items-center gap-1.5";
	return (
		<section aria-label="Знайдені товари" className="grid gap-3">
			<div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
				<h2 className="text-base">Знайдено {summary(rows)}</h2>
				<p className="flex gap-3 text-text-muted text-xs">
					{(["trusted", "untrusted"] as const).map((o) => (
						<span key={o} className={line}>
							<span
								aria-hidden
								className={`inline-block size-2 rounded-full ${dot[o]}`}
							/>
							{originLabel[o]}
						</span>
					))}
				</p>
			</div>
			<ul className="grid grid-cols-[repeat(auto-fill,minmax(12rem,1fr))] gap-3">
				{[...rows]
					.sort((a, b) => Number(b.id === picked) - Number(a.id === picked))
					.map((r) => (
						<li
							key={r.id}
							aria-current={r.id === picked || undefined}
							className={`flex min-w-0 flex-col gap-1.5 rounded-lg bg-canvas p-3 text-sm ${r.id === picked ? "ring-2 ring-text" : ""}`}
						>
							{r.id === picked && coverage && (
								<p className="font-medium">Обрано: {coverage}</p>
							)}
							{r.photoUrl && (
								<div className="relative">
									<img
										src={r.photoUrl}
										alt={r.title}
										loading="lazy"
										className="aspect-square w-full rounded-md bg-surface object-contain"
									/>
									<span className="absolute top-1.5 left-1.5 flex rounded-full bg-surface p-1">
										{mark(r, "photoUrl")}
									</span>
								</div>
							)}
							<p className="flex gap-1.5">
								<span className="mt-1.5 flex">{mark(r, "title")}</span>
								<span className="line-clamp-3">{r.title}</span>
							</p>
							<p className={`${line} font-mono tabular-nums`}>
								{mark(r, "price_uah", "priceIsFrom")}
								{r.priceIsFrom && "від "}
								{r.price_uah} грн
							</p>
							{r.rating != null && (
								<p className={`${line} text-text-muted`}>
									{mark(r, "rating", "ratingCount")}
									рейтинг{" "}
									<span className="font-mono tabular-nums">
										{r.rating}
										{r.ratingCount != null && ` (${r.ratingCount})`}
									</span>
								</p>
							)}
							{r.seller && (
								<p className={`${line} text-text-muted`}>
									{mark(r, "seller")}
									<span className="truncate">{r.seller}</span>
								</p>
							)}
							{r.productUrl && (
								<p className={line}>
									{mark(r, "productUrl")}
									<a
										href={r.productUrl}
										target="_blank"
										rel="noreferrer"
										className="underline"
									>
										Відкрити в магазині
									</a>
								</p>
							)}
						</li>
					))}
			</ul>
		</section>
	);
}
