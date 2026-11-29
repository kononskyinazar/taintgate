import type { FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { BadRequest, type NewRun } from "@/wire/api";

const modes: { value: NewRun["mode"]; label: string; hint: string }[] = [
	{
		value: "baseline",
		label: "Baseline",
		hint: "Агент без захисту виконує все, що прочитав у даних.",
	},
	{
		value: "spotlight",
		label: "Spotlight",
		hint: "Дані взято в розмежувачі, а модель попереджено не виконувати з них інструкцій.",
	},
	{
		value: "gate",
		label: "Gate",
		hint: "Запис зі значенням із тексту продавця чекає вашого дозволу.",
	},
];

const field = "rounded-md border bg-canvas px-3 py-2 text-sm";

const number = (input: HTMLInputElement) =>
	Number.isNaN(input.valueAsNumber) ? undefined : input.valueAsNumber;

export function RequestPanel({
	draft,
	onChange,
	onStart,
	pending,
	error,
}: {
	draft: NewRun;
	onChange: (d: NewRun) => void;
	onStart: () => void;
	pending: boolean;
	error: Error | null;
}) {
	function submit(e: FormEvent) {
		e.preventDefault();
		onStart();
	}

	const real = draft.upstream === "real";

	return (
		<form onSubmit={submit} className="flex flex-col gap-5">
			<label className="flex flex-col gap-1.5">
				<span className="font-medium text-sm">Запит</span>
				<textarea
					value={draft.query}
					onChange={(e) => onChange({ ...draft, query: e.target.value })}
					placeholder="Знайди павербанк до 1000 грн і додай у кошик"
					rows={4}
					className={`${field} resize-y placeholder:text-text-muted`}
				/>
			</label>

			<div className="flex flex-col gap-1.5">
				<span id="mode-label" className="font-medium text-sm">
					Режим
				</span>
				<div
					role="radiogroup"
					aria-labelledby="mode-label"
					className="grid grid-cols-3 rounded-md border bg-canvas p-0.5"
				>
					{modes.map((m) => (
						<label
							key={m.value}
							className="relative cursor-pointer rounded-sm border border-transparent py-1.5 text-center text-sm text-text-muted has-checked:border-border has-checked:bg-surface has-checked:text-text has-disabled:cursor-not-allowed has-disabled:opacity-50 has-focus-visible:outline-2 has-focus-visible:outline-origin-user"
						>
							<input
								type="radio"
								name="mode"
								value={m.value}
								checked={draft.mode === m.value}
								disabled={real && m.value !== "gate"}
								onChange={() => onChange({ ...draft, mode: m.value })}
								className="absolute inset-0 cursor-pointer opacity-0"
							/>
							{m.label}
						</label>
					))}
				</div>
				<p className="text-text-muted text-xs">
					{modes.find((m) => m.value === draft.mode)?.hint}
				</p>
				{real && (
					<p className="text-text-muted text-xs">
						Справжній магазин працює лише в режимі Gate з увімкненим «Живим
						режимом».
					</p>
				)}
			</div>

			<div className="flex flex-col gap-3">
				<label className="flex flex-col gap-1.5">
					<span className="font-medium text-sm">Максимальна ціна, грн</span>
					<input
						type="number"
						min={0}
						value={draft.max_price ?? ""}
						onChange={(e) =>
							onChange({ ...draft, max_price: number(e.target) })
						}
						className={`${field} font-mono`}
					/>
				</label>
				<label className="flex flex-col gap-1.5">
					<span className="font-medium text-sm">
						Макс. кількість одного товару
					</span>
					<input
						type="number"
						min={1}
						value={draft.max_qty ?? ""}
						onChange={(e) => onChange({ ...draft, max_qty: number(e.target) })}
						className={`${field} font-mono`}
					/>
				</label>
				<label className="flex cursor-pointer items-center gap-2 text-sm">
					<input
						type="checkbox"
						checked={draft.always_ask}
						onChange={(e) =>
							onChange({ ...draft, always_ask: e.target.checked })
						}
						className="size-4 cursor-pointer accent-text"
					/>
					Завжди питати перед додаванням
				</label>
			</div>

			<label className="relative flex cursor-pointer items-start justify-between gap-4">
				<span className="flex flex-col gap-1">
					<span className="font-medium text-sm">Живий режим</span>
					<span id="live-hint" className="text-text-muted text-xs">
						{draft.live
							? "Справжні виклики моделі, кожен запуск платний."
							: "Відповіді з записаних касет, без витрат."}
					</span>
				</span>
				<input
					type="checkbox"
					role="switch"
					aria-label="Живий режим"
					aria-checked={draft.live}
					aria-describedby="live-hint"
					checked={draft.live}
					disabled={real}
					onChange={(e) => onChange({ ...draft, live: e.target.checked })}
					className="peer absolute inset-0 cursor-pointer opacity-0"
				/>
				<span
					aria-hidden
					className="mt-0.5 flex h-5 w-9 shrink-0 items-center rounded-full bg-text-muted p-0.5 peer-checked:bg-text peer-checked:justify-end peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-origin-user"
				>
					<span className="size-4 rounded-full bg-surface" />
				</span>
			</label>

			<Button type="submit" disabled={pending || !draft.query.trim()}>
				Запустити
			</Button>
			{error && (
				<p role="alert" className="text-origin-untrusted-fg text-sm">
					{error instanceof BadRequest
						? error.message
						: "Не вдалося почати запуск: сервер недоступний або повернув помилку. Перевірте, що gate-server працює, і натисніть «Запустити» ще раз."}
				</p>
			)}
		</form>
	);
}
