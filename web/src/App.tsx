import { useMutation, useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { ThemeToggle } from "./components/ThemeToggle";
import { Button } from "./components/ui/button";
import { Skeleton } from "./components/ui/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./components/ui/tabs";
import { EvalPage } from "./eval/EvalPage";
import { ApprovalDialog } from "./run/ApprovalDialog";
import { type Protection, protections, summary } from "./run/derive";
import { PlanGraph } from "./run/PlanGraph";
import { Protections } from "./run/Protections";
import { Results } from "./run/Results";
import { RunSummary } from "./run/RunSummary";
import { Trace } from "./run/Trace";
import { ConnectPage } from "./shell/ConnectPage";
import { RequestPanel } from "./shell/RequestPanel";
import { UpstreamSwitch } from "./shell/UpstreamSwitch";
import {
	type NewRun,
	pendingQuery,
	type Stream,
	startRun,
	useRun,
} from "./wire/api";

const streamAlert: Record<Exclude<Stream, "open">, string> = {
	lost: "Зв'язок із сервером перервався. Браузер підключається знову сам; якщо план не оновиться, перевірте gate-server і натисніть «Запустити» ще раз.",
	closed:
		"Запуск недоступний: сервер його не знає, можливо, після перезапуску. Натисніть «Запустити», щоб почати його знову.",
	protocol:
		"Сервер надіслав подію несподіваної форми, тому трасу зупинено. Перевірте, що web і gate-server з однієї версії, і натисніть «Запустити» ще раз.",
};

export default function App() {
	const [route, setRoute] = useState("run");
	const [draft, setDraft] = useState<NewRun>({
		query: "",
		mode: "gate",
		always_ask: false,
		live: false,
		upstream: "mock",
	});
	const [runId, setRunId] = useState<string>();
	const [selected, setSelected] = useState<number>();
	const [details, setDetails] = useState(false);
	const resultsPanel = useRef<HTMLElement>(null);
	const [session, setSession] = useState<
		Record<string, { query: string; items: Protection[] }>
	>({});
	const start = useMutation({
		...startRun,
		onSuccess: (id, d) => {
			setSession((s) => ({ ...s, [id]: { query: d.query, items: [] } }));
			show(id);
			// On a phone the results sit below the whole form; bring them into view.
			resultsPanel.current?.scrollIntoView({ block: "nearest" });
		},
	});
	const { run, stream } = useRun(runId);
	const waiting = useQuery(pendingQuery).data?.find((p) => p.run_id !== runId);
	// Keyed on `run` alone: right after runId changes, `run` still holds the previous run until useRun resets it.
	// biome-ignore lint/correctness/useExhaustiveDependencies: runId is read, not watched, on purpose
	useEffect(() => {
		if (runId)
			setSession((s) => ({
				...s,
				[runId]: { ...s[runId], items: protections(run) },
			}));
	}, [run]);
	const guarded = Object.entries(session)
		.filter(([, r]) => r.items.length)
		.reverse();
	const count = guarded.reduce((n, [, r]) => n + r.items.length, 0);
	const shown = runId && !start.isPending;
	const alert = !shown
		? undefined
		: stream !== "open"
			? streamAlert[stream]
			: run.failure &&
				`Запуск зупинився з помилкою: ${run.failure}. Змініть запит або натисніть «Запустити» ще раз.`;

	function show(id: string) {
		setSelected(undefined);
		setRunId(id);
	}

	function go(d: NewRun) {
		setDraft(d);
		start.mutate(d);
	}

	return (
		<Tabs
			value={route}
			onValueChange={setRoute}
			className="min-h-dvh gap-0 lg:h-dvh"
		>
			<header className="flex flex-wrap items-center gap-x-6 gap-y-2 border-b px-4 py-2.5">
				<h1 className="text-base">TaintGate</h1>
				<TabsList className="max-sm:order-last max-sm:h-auto max-sm:flex-wrap max-sm:*:h-8">
					<TabsTrigger value="run">Запуск</TabsTrigger>
					<TabsTrigger value="eval">Оцінка</TabsTrigger>
					<TabsTrigger value="protected">Захищено ({count})</TabsTrigger>
					<TabsTrigger value="connect">Підключити до Claude</TabsTrigger>
				</TabsList>
				<div className="ml-auto flex items-center gap-2">
					<UpstreamSwitch draft={draft} onChange={setDraft} />
					<ThemeToggle />
				</div>
			</header>

			<TabsContent
				value="run"
				className="grid min-h-0 gap-3 p-3 lg:grid-cols-[20rem_minmax(0,1fr)_22rem]"
			>
				{waiting && (
					<section
						aria-label="Claude чекає вашого рішення"
						className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-md bg-origin-approved-bg px-3 py-2 text-origin-approved-fg text-sm lg:col-span-3"
					>
						<p>Claude чекає вашого рішення: «{waiting.query}»</p>
						<Button
							onClick={() => {
								setSession((s) => ({
									...s,
									[waiting.run_id]: { query: waiting.query, items: [] },
								}));
								show(waiting.run_id);
							}}
						>
							Відкрити
						</Button>
					</section>
				)}
				<section
					aria-label="Параметри запуску"
					className="panel overflow-auto p-4"
				>
					<RequestPanel
						draft={draft}
						onChange={setDraft}
						onStart={() => go(draft)}
						pending={start.isPending}
						error={start.error}
					/>
				</section>
				<section
					ref={resultsPanel}
					aria-label="Результати"
					className="panel flex min-h-96 flex-col gap-4 overflow-auto p-4"
				>
					{alert && (
						<p
							role="alert"
							className="max-w-[70ch] rounded-md bg-origin-untrusted-bg px-3 py-2 text-origin-untrusted-fg text-sm"
						>
							{alert}
						</p>
					)}
					{shown && run.noMatch && (
						<section
							aria-label="Нічого не знайдено"
							className="grid max-w-[60ch] gap-1.5 text-sm"
						>
							<h2 className="text-base">Нічого не знайдено</h2>
							<p>
								За запитом «{session[runId]?.query}» магазин не має відповідного
								товару.
							</p>
							{run.results && (
								<p>
									Пошук знайшов {summary(run.results.rows)}, але жоден не
									відповідає запиту.
								</p>
							)}
							<p className="text-text-muted">
								Спробуйте сформулювати інакше: назвіть тип товару простіше або
								приберіть суворий фільтр, як-от мінімальний рейтинг чи
								максимальну ціну.
							</p>
						</section>
					)}
					{shown && run.results ? (
						<Results results={run.results} />
					) : shown && run.noMatch ? null : shown && run.state !== "live" ? (
						<p className="max-w-[60ch] text-text-muted">
							{run.plan
								? "Цей запуск не показав товарів. Кроки плану в «Деталях»."
								: "Цей режим не складає плану: агент викликав інструменти напряму. Кошик і телеметрія праворуч."}
						</p>
					) : start.isPending ||
						(shown && (stream === "open" || stream === "lost")) ? (
						<div
							aria-busy="true"
							className="grid grid-cols-[repeat(auto-fill,minmax(12rem,1fr))] gap-3"
						>
							<span className="sr-only">Агент шукає товари.</span>
							{[0, 1, 2].map((i) => (
								<Skeleton key={i} className="h-40 rounded-lg" />
							))}
						</div>
					) : (
						!runId && (
							<p className="text-text-muted">
								Ще немає запусків. Напишіть запит ліворуч.
							</p>
						)
					)}
					<details
						className="mt-auto border-t pt-3"
						onToggle={(e) => setDetails(e.currentTarget.open)}
					>
						<summary className="cursor-pointer text-sm">Деталі</summary>
						<div className="mt-3 grid gap-4">
							{/* React Flow fits the view on mount; mounted while closed, it fits a zero-size box. */}
							{details && shown && run.plan && (
								<section aria-label="План" className="h-[28rem]">
									<PlanGraph
										nodes={run.nodes}
										edges={run.edges}
										selected={selected}
										onSelect={setSelected}
									/>
								</section>
							)}
							<Trace run={run} selected={selected} />
						</div>
					</details>
				</section>
				<section
					aria-label="Підсумок"
					className="panel min-h-48 overflow-auto p-4"
				>
					<RunSummary run={run} real={draft.upstream === "real"} />
				</section>
			</TabsContent>

			<TabsContent value="eval" className="min-h-0 overflow-auto p-3">
				<EvalPage
					onReplay={(r) => {
						setRoute("run");
						go({ ...r, always_ask: false, live: false, upstream: "mock" });
					}}
				/>
			</TabsContent>
			<TabsContent value="protected" className="min-h-0 overflow-auto p-3">
				<section
					aria-label="Захищено за сесію"
					className="panel grid max-w-3xl gap-6 p-4 text-sm"
				>
					{guarded.length ? (
						guarded.map(([id, r]) => (
							<section key={id} aria-label={r.query} className="grid gap-2">
								<button
									type="button"
									className="justify-self-start text-left underline underline-offset-4"
									onClick={() => {
										show(id);
										setRoute("run");
									}}
								>
									Запуск «{r.query}»
								</button>
								<Protections items={r.items} />
							</section>
						))
					) : (
						<p className="text-text-muted">
							Ще нічого не заблоковано й не надіслано на схвалення. Тут
							з'являться такі записи з усіх запусків цієї сесії.
						</p>
					)}
				</section>
			</TabsContent>
			<TabsContent value="connect" className="min-h-0 overflow-auto p-3">
				<ConnectPage />
			</TabsContent>
			<footer className="border-t px-4 py-2 text-text-muted text-xs">
				Неофіційний проєкт, не пов'язаний з monobank
			</footer>
			<ApprovalDialog approval={run.approval} results={run.results} />
		</Tabs>
	);
}
