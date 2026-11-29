import { useQuery } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { cartQuery } from "@/wire/api";
import { Checkout } from "./Checkout";
import type { Run } from "./derive";

type Line = {
	key: string;
	title?: string;
	seller?: string;
	qty: number;
	price?: number;
	old?: number | null;
	unpaid?: boolean;
};

export function Cart({ real, mock }: { real: boolean; mock: Run["cart"] }) {
	const q = useQuery({ ...cartQuery, enabled: real });

	if (!real)
		return (
			mock && (
				<Lines
					lines={mock.map((c) => ({
						key: c.id,
						title: c.item?.title,
						seller: c.item?.seller,
						qty: c.qty,
						price: c.item?.price_uah,
					}))}
				/>
			)
		);

	if (q.error)
		return (
			<div role="alert" className="grid justify-items-start gap-2">
				<p>
					Не вдалося прочитати кошик у магазині ({q.error.message}). Перевірте,
					що gate-server запущено з --upstream real, і спробуйте ще раз.
				</p>
				<Button
					variant="outline"
					disabled={q.isFetching}
					onClick={() => q.refetch()}
				>
					Спробувати ще раз
				</Button>
			</div>
		);

	if (!q.data)
		return (
			<div aria-busy="true" className="grid gap-2">
				<span className="sr-only">Читаю кошик у магазині.</span>
				<Skeleton className="h-10 w-full" />
				<Skeleton className="h-10 w-full" />
			</div>
		);

	const { lines, totalUah, discountUah, readyForCheckout } = q.data;
	return (
		<>
			<Lines
				lines={lines.map((l) => ({
					key: l.offerId,
					title: l.title,
					seller: l.sellerName,
					qty: l.quantity,
					price: l.priceUah,
					old: l.oldPriceUah,
					unpaid: l.available === false || l.selectedForCheckout === false,
				}))}
			/>
			{lines.length > 0 && (
				<dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 border-t pt-1.5 [&_dd]:text-right [&_dd]:font-mono [&_dd]:tabular-nums">
					{!!discountUah && (
						<>
							<dt className="text-text-muted">Знижка</dt>
							<dd>−{discountUah} грн</dd>
						</>
					)}
					<dt>Разом</dt>
					<dd>{totalUah} грн</dd>
				</dl>
			)}
			{lines.length > 0 && <Checkout ready={!!readyForCheckout} />}
		</>
	);
}

function Lines({ lines }: { lines: Line[] }) {
	if (!lines.length) return <p>Кошик порожній.</p>;
	return (
		<ul className="grid gap-2">
			{lines.map((l) => (
				<li
					key={l.key}
					className="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-3"
				>
					<span className={l.title ? undefined : "font-mono"}>
						{l.title ?? l.key}
					</span>
					<span className="text-right font-mono tabular-nums">
						{l.price === undefined ? (
							`× ${l.qty}`
						) : (
							<>
								{l.qty} ×{" "}
								{!!l.old && l.old !== l.price && (
									<>
										<s className="text-text-muted">{l.old}</s>{" "}
									</>
								)}
								{l.price} грн
							</>
						)}
					</span>
					{(l.seller || l.unpaid) && (
						<span className="col-span-2 text-text-muted text-xs">
							{l.seller}
							{l.seller && l.unpaid && " · "}
							{l.unpaid && "не враховано в сумі"}
						</span>
					)}
				</li>
			))}
		</ul>
	);
}
