import { Cart } from "./Cart";
import { Chain } from "./Chain";
import {
	type BlockReason,
	protections,
	type Run,
	type Telemetry,
} from "./derive";
import { Protections } from "./Protections";

const blockedCopy: Record<BlockReason, string> = {
	denied: "Запис відхилено людиною.",
	timeout:
		"Запис не виконано: на запит схвалення ніхто не відповів за 10 хвилин.",
	OverBudget: "Запис заблоковано: ціна перевищує ліміт запиту.",
	OverQty: "Запис заблоковано: кількість перевищує ваш ліміт на один товар.",
	RunId: "Запис відхилено: схвалення видано для іншого запуску.",
	PlanHash: "Запис відхилено: план змінився після схвалення.",
	Args: "Запис відхилено: аргументи змінилися після схвалення.",
};

export function RunSummary({ run, real }: { run: Run; real: boolean }) {
	const { blocked, approval, cart, telemetry } = run;
	const guarded = protections(run);
	const asked =
		blocked && approval?.step === blocked.step ? approval : undefined;
	return (
		<div className="grid gap-6 text-sm">
			{!(blocked || cart || real || telemetry.length) && (
				<p className="text-text-muted">
					Тут з'являться кошик і витрати запуску.
				</p>
			)}
			{(blocked || cart || real) && (
				<section aria-label="Кошик" className="grid gap-1.5">
					<h3 className="text-sm">Кошик</h3>
					{blocked && (
						<p className="text-origin-untrusted-fg">
							{blockedCopy[blocked.reason]}
						</p>
					)}
					{asked && <Chain links={asked.chain} />}
					{run.noMatch && (
						<p className="text-text-muted">
							Нічого не додано: відповідного товару не знайдено.
						</p>
					)}
					<Cart real={real} mock={cart} />
				</section>
			)}

			{(guarded.length > 0 || run.state !== "live") && (
				<section aria-label="Захищено" className="grid gap-1.5">
					<h3 className="text-sm">Захищено</h3>
					{guarded.length ? (
						<Protections items={guarded} />
					) : (
						<p className="text-text-muted">Цей запуск нічого не блокував.</p>
					)}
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
