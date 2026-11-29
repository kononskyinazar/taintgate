import { useQuery } from "@tanstack/react-query";
import { configQuery, type NewRun } from "@/wire/api";

const shops: { value: NewRun["upstream"]; label: string }[] = [
	{ value: "real", label: "Справжній магазин" },
	{ value: "mock", label: "Тестовий магазин (для оцінки)" },
];

const howTo =
	"Щоб увімкнути справжній магазин: gate-server login, потім cargo run -p gate-server -- serve --live --upstream real.";

export function UpstreamSwitch({
	draft,
	onChange,
}: {
	draft: NewRun;
	onChange: (d: NewRun) => void;
}) {
	const real = useQuery(configQuery).data?.real === true;

	return (
		<div className="flex flex-wrap items-center gap-x-3 gap-y-1">
			<div
				role="radiogroup"
				aria-label="Магазин"
				aria-describedby={real ? undefined : "upstream-hint"}
				className="inline-flex min-h-8 rounded-md border bg-canvas p-0.5"
			>
				{shops.map((s) => {
					const disabled = s.value === "real" && !real;
					return (
						<label
							key={s.value}
							title={disabled ? howTo : undefined}
							className="relative flex cursor-pointer items-center rounded-sm border border-transparent px-3 py-1 text-balance text-sm leading-tight text-text-muted has-checked:border-border has-checked:bg-surface has-checked:text-text has-disabled:cursor-not-allowed has-disabled:opacity-50 has-focus-visible:outline-2 has-focus-visible:outline-origin-user"
						>
							<input
								type="radio"
								name="upstream"
								value={s.value}
								disabled={disabled}
								checked={draft.upstream === s.value}
								onChange={() =>
									onChange(
										s.value === "real"
											? { ...draft, upstream: "real", mode: "gate", live: true }
											: { ...draft, upstream: "mock" },
									)
								}
								className="absolute inset-0 cursor-pointer opacity-0 disabled:cursor-not-allowed"
							/>
							{s.label}
						</label>
					);
				})}
			</div>
			{!real && (
				<p id="upstream-hint" className="text-text-muted text-xs">
					Щоб увімкнути справжній магазин:{" "}
					<code className="font-mono">gate-server login</code>, потім{" "}
					<code className="font-mono wrap-anywhere">
						cargo run -p gate-server -- serve --live --upstream real
					</code>
					.
				</p>
			)}
		</div>
	);
}
