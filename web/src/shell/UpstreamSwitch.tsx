import { useQuery } from "@tanstack/react-query";
import { configQuery, type NewRun } from "@/wire/api";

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
	const live = draft.upstream === "real";

	return (
		<label
			title={`Тестовий магазин — для оцінки.${real ? "" : ` ${howTo}`}`}
			className="flex h-8 items-center gap-2 rounded-md border bg-canvas pl-2.5 text-xs has-focus-visible:outline-2 has-focus-visible:outline-origin-user"
		>
			<span
				aria-hidden
				className={`size-2 shrink-0 rounded-full ${live ? "bg-origin-trusted" : "bg-text-muted"}`}
			/>
			<select
				aria-label="Магазин"
				aria-description={real ? undefined : howTo}
				value={draft.upstream}
				onChange={(e) =>
					onChange(
						e.target.value === "real"
							? { ...draft, upstream: "real", mode: "gate", live: true }
							: { ...draft, upstream: "mock" },
					)
				}
				className="h-full cursor-pointer bg-transparent pr-2 outline-none"
			>
				<option value="real" disabled={!real}>
					Справжній магазин
				</option>
				<option value="mock">Тестовий магазин</option>
			</select>
		</label>
	);
}
