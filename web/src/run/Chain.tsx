import { OriginPill } from "@/components/OriginPill";
import type { Link } from "./derive";

export function Chain({ links }: { links: Link[] }) {
	return (
		<section aria-label="Ланцюжок походження" className="grid gap-1.5">
			<h3 className="text-sm">Звідки значення</h3>
			<ol className="grid gap-1.5 text-sm">
				{links.map((l) => (
					<li
						key={l.key}
						className="grid grid-cols-[7rem_minmax(0,1fr)] items-baseline gap-2"
					>
						<span className="text-text-muted">
							{l.label} <span className="font-mono text-xs">{l.detail}</span>
						</span>
						<span>
							<OriginPill origin={l.origin}>{l.value}</OriginPill>
						</span>
					</li>
				))}
			</ol>
		</section>
	);
}
