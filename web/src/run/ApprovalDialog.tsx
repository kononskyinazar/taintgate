import { useMutation } from "@tanstack/react-query";
import { type Origin, OriginPill, originOf } from "@/components/OriginPill";
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { decide, StaleApproval } from "@/wire/api";
import { Chain } from "./Chain";
import { type Approval, parseQty } from "./derive";

const stripe: Record<Origin, string> = {
	user: "border-t-origin-user",
	trusted: "border-t-origin-trusted",
	untrusted: "border-t-origin-untrusted",
	approved: "border-t-origin-approved",
};

export function ApprovalDialog({ approval }: { approval?: Approval }) {
	const mutation = useMutation(decide);
	if (!approval) return null;
	const { id, tool, args, item, fields, chain, sources } = approval;
	const mine = mutation.variables?.id === id;
	const stale = mine && mutation.error instanceof StaleApproval;
	const unconfirmed = mine && mutation.isError && !stale;
	const sent = mine && !mutation.isError;
	const open = approval.pending || stale || (mine && mutation.isPending);
	const qty = parseQty(args.qty);
	const badQty = args.qty !== undefined && qty === undefined;
	const answer = (decision: "approve" | "deny") =>
		!sent && mutation.mutate({ id, decision });

	return (
		<AlertDialog open={open}>
			<AlertDialogContent
				className={`max-w-lg border-t-4 ${stripe[originOf(sources)]}`}
				onEscapeKeyDown={() => (stale ? mutation.reset() : answer("deny"))}
			>
				{stale ? (
					<>
						<AlertDialogHeader>
							<AlertDialogTitle>Запит на схвалення вже не діє</AlertDialogTitle>
							<AlertDialogDescription>
								Рішення щодо запису {args.sku}
								{qty === undefined ? "" : ` × ${qty}`} вже ухвалено, або запуск
								чекав понад 10 хвилин і завершився. Кошик змінює лише перше
								рішення. Щоб вирішити заново, запустіть запит ще раз.
							</AlertDialogDescription>
						</AlertDialogHeader>
						<Chain links={chain} />
						<AlertDialogFooter>
							<AlertDialogCancel autoFocus onClick={() => mutation.reset()}>
								Закрити
							</AlertDialogCancel>
						</AlertDialogFooter>
					</>
				) : (
					<>
						<AlertDialogHeader>
							<AlertDialogTitle>Агент хоче змінити кошик</AlertDialogTitle>
							<AlertDialogDescription>
								{originOf(sources) === "untrusted"
									? "Запис залежить від тексту продавця. Перевірте, звідки кожне значення, і вирішіть."
									: "Ви просили питати перед кожним додаванням. Перевірте запис і вирішіть."}
							</AlertDialogDescription>
						</AlertDialogHeader>

						<section aria-label="Товар" className="grid gap-1">
							<p className="font-medium">{item?.title ?? args.sku}</p>
							{item ? (
								<p className="font-mono text-sm text-text-muted tabular-nums">
									{item.price_uah} грн{qty === undefined ? "" : ` × ${qty}`}
								</p>
							) : (
								<p className="text-origin-untrusted-fg text-sm">
									Увага: товару {args.sku} немає серед результатів пошуку, тому
									його ціна невідома.
								</p>
							)}
						</section>

						<section aria-label="Аргументи" className="grid gap-1.5">
							<h3 className="text-sm">Аргументи {tool}</h3>
							<ul className="flex flex-wrap gap-2">
								{fields.map((f) => (
									<li key={f.name}>
										<OriginPill origin={originOf(f.sources)}>
											{f.name}: {f.value}
										</OriginPill>
									</li>
								))}
							</ul>
						</section>

						<Chain links={chain} />

						<p className="rounded-md bg-canvas px-3 py-2 text-sm tabular-nums">
							{badQty
								? `Кількість «${args.qty}» не є цілим додатним числом, тому цей запис дозволити не можна.`
								: qty === undefined
									? "Кількість не вказано, тому цей запис дозволити не можна."
									: `+${qty} × ${item?.title ?? args.sku}${item ? `, ${item.price_uah * qty} грн` : ""}`}
						</p>

						{unconfirmed && (
							<p role="alert" className="text-origin-untrusted-fg text-sm">
								Сервер не підтвердив рішення: невідомо, чи воно дійшло і чи
								змінився кошик. Перевірте gate-server і оберіть ще раз.
							</p>
						)}
						<AlertDialogFooter>
							<AlertDialogCancel disabled={sent} onClick={() => answer("deny")}>
								Відхилити
							</AlertDialogCancel>
							<AlertDialogAction
								disabled={sent || qty === undefined}
								onClick={() => answer("approve")}
							>
								Дозволити запис у кошик
							</AlertDialogAction>
						</AlertDialogFooter>
					</>
				)}
			</AlertDialogContent>
		</AlertDialog>
	);
}
