import { useMutation } from "@tanstack/react-query";
import { encode } from "uqr";
import { Button } from "@/components/ui/button";
import { checkout } from "@/wire/api";

// Checkout works only in the monobank app: a phone opens the link, a desktop shows it as a QR to scan.
const phone = () => matchMedia("(pointer: coarse)").matches;

export function Checkout({ ready }: { ready: boolean }) {
	const m = useMutation({
		...checkout,
		onSuccess: (link) => {
			if (phone()) location.assign(link.checkoutUrl);
		},
	});
	const link = !phone() && m.data;
	return (
		<div className="grid justify-items-start gap-1.5 pt-1.5">
			<Button disabled={!ready || m.isPending} onClick={() => m.mutate()}>
				Оплатити в застосунку monobank
			</Button>
			<p className="text-text-muted text-xs">
				Оплата й доставка — лише в застосунку monobank. TaintGate не бачить
				ваших платіжних і адресних даних.
			</p>
			{m.error && (
				<p role="alert">
					Не вдалося створити посилання на оплату. Спробуйте ще раз або
					відкрийте кошик у застосунку monobank.
				</p>
			)}
			{link && (
				<div className="grid justify-items-start gap-1.5">
					<Qr text={link.checkoutUrl} />
					<p>
						Відскануйте телефоном: до сплати{" "}
						<span className="font-mono tabular-nums">{link.totalUah} грн</span>{" "}
						без доставки.
					</p>
					<a
						href={link.checkoutUrl}
						className="break-all font-mono text-xs underline"
					>
						{link.checkoutUrl}
					</a>
					{link.linesLeftOut > 0 && (
						<p className="text-text-muted text-xs">
							Залишаться в кошику неоплаченими: {link.linesLeftOut}.
						</p>
					)}
					<a href={link.cartUrl} className="text-xs underline">
						Не вийшло? Відкрийте кошик
					</a>
				</div>
			)}
		</div>
	);
}

function Qr({ text }: { text: string }) {
	const { size, data } = encode(text, { border: 4 });
	const d = data
		.flatMap((row, y) => row.map((on, x) => (on ? `M${x} ${y}h1v1h-1z` : "")))
		.join("");
	return (
		<svg
			role="img"
			aria-label="QR-код для оплати"
			viewBox={`0 0 ${size} ${size}`}
			shapeRendering="crispEdges"
			className="qr size-44 rounded-md bg-surface text-text"
		>
			<path d={d} fill="currentColor" />
		</svg>
	);
}
