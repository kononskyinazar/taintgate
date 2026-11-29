import type { ReactNode } from "react";
import type { Source } from "@/gen/Source";

export type Origin = "user" | "trusted" | "untrusted" | "approved";

export const originLabel: Record<Origin, string> = {
	user: "запит користувача",
	trusted: "системне поле",
	untrusted: "текст продавця",
	approved: "схвалено людиною",
};

export function originOf(sources: Source[]): Origin {
	const kinds = sources.map((s) =>
		typeof s === "string" ? s : Object.keys(s)[0],
	);
	if (kinds.includes("Approved")) return "approved";
	if (kinds.includes("Untrusted") || kinds.includes("ControlUntrusted"))
		return "untrusted";
	if (kinds.includes("Trusted")) return "trusted";
	return "user";
}

const tone: Record<Origin, string> = {
	user: "bg-origin-user-bg text-origin-user-fg",
	trusted: "bg-origin-trusted-bg text-origin-trusted-fg",
	untrusted: "bg-origin-untrusted-bg text-origin-untrusted-fg",
	approved: "bg-origin-approved-bg text-origin-approved-fg",
};

export function OriginPill({
	origin,
	children,
}: {
	origin: Origin;
	children: ReactNode;
}) {
	return (
		<span
			title={originLabel[origin]}
			className={`inline-flex items-center rounded-full px-2 py-0.5 font-mono text-xs ${tone[origin]}`}
		>
			{children}
		</span>
	);
}
