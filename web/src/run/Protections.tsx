import type { Protection } from "./derive";

const tone = (outcome: string) =>
	outcome === "Схвалено"
		? "text-origin-approved-fg"
		: outcome === "Чекає рішення"
			? "text-text-muted"
			: "text-origin-untrusted-fg";

export function Protections({ items }: { items: Protection[] }) {
	return (
		<ul className="grid gap-3">
			{items.map((p) => (
				<li key={p.kind} className="grid gap-0.5">
					<p>
						<span className="font-medium">{p.kind}</span>
						{p.product && `: ${p.product}`}
					</p>
					<p className="text-text-muted">
						{p.reason}
						{p.quote && (
							<>
								{" «"}
								<mark className="rounded-sm bg-origin-untrusted-bg px-0.5 text-origin-untrusted-fg">
									{p.quote}
								</mark>
								»
							</>
						)}
					</p>
					<p className={tone(p.outcome)}>{p.outcome}</p>
				</li>
			))}
		</ul>
	);
}
