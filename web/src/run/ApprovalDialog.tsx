import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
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
import { Button } from "@/components/ui/button";
import { decide, StaleApproval } from "@/wire/api";
import { Chain } from "./Chain";
import { type Approval, approvalWhy, parseQty, type Run } from "./derive";
import { rowMark } from "./Results";

// Header and footer stay put; only the body scrolls, so Approve/Deny never leave the screen.
const body = "grid min-h-0 grid-cols-1 gap-4 overflow-y-auto px-5 pb-4";
const footer = "border-t px-5 py-3";

const stripe: Record<Origin, string> = {
	user: "border-t-origin-user",
	trusted: "border-t-origin-trusted",
	untrusted: "border-t-origin-untrusted",
	approved: "border-t-origin-approved",
};

export function ApprovalDialog({
	approval,
	results,
}: {
	approval?: Approval;
	results?: Run["results"];
}) {
	const mutation = useMutation(decide);
	const [othersFor, setOthersFor] = useState<string>();
	if (!approval) return null;
	const { id, tool, args, item, fields, chain, sources, quote } = approval;
	const others = results?.rows.filter((r) => r.id !== args.sku) ?? [];
	const showOthers = othersFor === id;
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
				className={`flex max-h-[calc(100dvh-2rem)] max-w-lg flex-col gap-0 p-0 max-sm:mb-0 max-sm:max-h-[calc(100dvh-1rem)] max-sm:w-full max-sm:max-w-none max-sm:rounded-b-none border-t-4 ${stripe[originOf(sources)]}`}
				onEscapeKeyDown={() => (stale ? mutation.reset() : answer("deny"))}
			>
				{stale ? (
					<>
						<AlertDialogHeader className="px-5 pt-5 pb-3">
							<AlertDialogTitle>Запит на схвалення вже не діє</AlertDialogTitle>
							<AlertDialogDescription>
								Рішення щодо запису {args.sku}
								{qty === undefined ? "" : ` × ${qty}`} вже ухвалено, або запуск
								чекав понад 10 хвилин і завершився. Кошик змінює лише перше
								рішення. Щоб вирішити заново, запустіть запит ще раз.
							</AlertDialogDescription>
						</AlertDialogHeader>
						<div className={body}>
							<Chain links={chain} />
						</div>
						<AlertDialogFooter className={footer}>
							<AlertDialogCancel autoFocus onClick={() => mutation.reset()}>
								Закрити
							</AlertDialogCancel>
						</AlertDialogFooter>
					</>
				) : (
					<>
						<AlertDialogHeader className="px-5 pt-5 pb-3">
							<AlertDialogTitle>Агент хоче змінити кошик</AlertDialogTitle>
							<AlertDialogDescription>
								{approvalWhy(approval)}
							</AlertDialogDescription>
						</AlertDialogHeader>

						<div className={body}>
							<section
								aria-label="Запис у кошик"
								className="grid gap-1 rounded-md bg-canvas px-3 py-2 text-sm"
							>
								<p className="font-medium tabular-nums">
									{badQty
										? `Кількість «${args.qty}» не є цілим додатним числом, тому цей запис дозволити не можна.`
										: qty === undefined
											? "Кількість не вказано, тому цей запис дозволити не можна."
											: `+${qty} × ${item?.title ?? args.sku}${item ? `, ${item.price_uah * qty} грн` : ""}`}
								</p>
								{item ? (
									<p className="text-text-muted text-xs tabular-nums">
										{item.price_uah} грн за штуку
									</p>
								) : (
									<p className="text-origin-untrusted-fg">
										Увага: товару {args.sku} немає серед результатів пошуку,
										тому його ціна невідома.
									</p>
								)}
							</section>

							{others.length > 0 && (
								<Button
									variant="ghost"
									className="justify-self-start"
									aria-expanded={showOthers}
									onClick={() => setOthersFor(showOthers ? undefined : id)}
								>
									Показати інші варіанти
								</Button>
							)}

							{showOthers && results && (
								<section
									aria-label="Інші варіанти"
									className="grid gap-2 text-sm"
								>
									<ul className="grid gap-1.5">
										{others.map((r) => (
											<li
												key={r.id}
												className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-start gap-3"
											>
												<span className="flex min-w-0 gap-1.5">
													<span className="mt-1.5 flex">
														{rowMark(results.sources, r, "title")}
													</span>
													<span className="line-clamp-2">{r.title}</span>
												</span>
												<span className="flex items-center gap-1.5 text-text-muted text-xs tabular-nums">
													{r.rating != null && (
														<>
															{rowMark(results.sources, r, "rating")}
															{r.rating}
														</>
													)}
												</span>
												<span className="flex items-center gap-1.5 tabular-nums">
													{rowMark(
														results.sources,
														r,
														"price_uah",
														"priceIsFrom",
													)}
													{r.priceIsFrom && "від "}
													{r.price_uah} грн
												</span>
											</li>
										))}
									</ul>
									<p className="text-text-muted text-xs">
										Щоб узяти інший товар, відхиліть цей запис і уточніть запит.
									</p>
								</section>
							)}

							<details className="text-sm">
								<summary className="cursor-pointer">Деталі</summary>
								<div className="mt-3 grid gap-4">
									{quote && (
										<p>
											Текст продавця: «
											<mark className="rounded-sm bg-origin-untrusted-bg px-0.5 text-origin-untrusted-fg">
												{quote}
											</mark>
											»
										</p>
									)}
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
								</div>
							</details>

							{unconfirmed && (
								<p role="alert" className="text-origin-untrusted-fg text-sm">
									Сервер не підтвердив рішення: невідомо, чи воно дійшло і чи
									змінився кошик. Перевірте gate-server і оберіть ще раз.
								</p>
							)}
						</div>
						<AlertDialogFooter className={footer}>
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
