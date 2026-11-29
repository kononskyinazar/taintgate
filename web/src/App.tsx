import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { ThemeToggle } from "./components/ThemeToggle";
import { Skeleton } from "./components/ui/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./components/ui/tabs";
import { EvalPage } from "./eval/EvalPage";
import { ApprovalDialog } from "./run/ApprovalDialog";
import { PlanGraph } from "./run/PlanGraph";
import { Trace } from "./run/Trace";
import { RequestPanel } from "./shell/RequestPanel";
import { UpstreamSwitch } from "./shell/UpstreamSwitch";
import { type NewRun, type Stream, startRun, useRun } from "./wire/api";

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
	const start = useMutation({
		...startRun,
		onSuccess: (id) => {
			setSelected(undefined);
			setRunId(id);
		},
	});
	const { run, stream } = useRun(runId);
	const shown = runId && !start.isPending;
	const alert = !shown
		? undefined
		: stream !== "open"
			? streamAlert[stream]
			: run.failure &&
				`Запуск зупинився з помилкою: ${run.failure}. Змініть запит або натисніть «Запустити» ще раз.`;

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
				<TabsList>
					<TabsTrigger value="run">Запуск</TabsTrigger>
					<TabsTrigger value="eval">Оцінка</TabsTrigger>
				</TabsList>
				<UpstreamSwitch draft={draft} onChange={setDraft} />
				<div className="ml-auto">
					<ThemeToggle />
				</div>
			</header>

			<TabsContent
				value="run"
				className="grid min-h-0 gap-3 p-3 lg:grid-cols-[20rem_minmax(0,1fr)_22rem]"
			>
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
					aria-label="План"
					className="panel grid min-h-96 grid-rows-[auto_minmax(0,1fr)] overflow-hidden"
				>
					{alert && (
						<p
							role="alert"
							className="m-3 mb-0 max-w-[70ch] rounded-md bg-origin-untrusted-bg px-3 py-2 text-origin-untrusted-fg text-sm"
						>
							{alert}
						</p>
					)}
					<div className="row-start-2 grid min-h-0">
						{shown && run.plan ? (
							<PlanGraph
								nodes={run.nodes}
								edges={run.edges}
								selected={selected}
								onSelect={setSelected}
							/>
						) : shown && run.state === "finished" ? (
							<p className="place-self-center max-w-[60ch] px-6 text-center text-text-muted">
								Цей режим не складає плану: агент викликав інструменти напряму.
								Кошик і телеметрія праворуч.
							</p>
						) : start.isPending ||
							(shown &&
								run.state === "live" &&
								(stream === "open" || stream === "lost")) ? (
							<div
								aria-busy="true"
								className="flex flex-col items-center justify-center gap-10 p-6"
							>
								<span className="sr-only">Агент складає план.</span>
								{[0, 1, 2].map((i) => (
									<Skeleton key={i} className="h-20 w-60 rounded-lg" />
								))}
							</div>
						) : (
							!runId && (
								<p className="place-self-center px-6 text-center text-text-muted">
									Ще немає запусків. Напишіть запит ліворуч.
								</p>
							)
						)}
					</div>
				</section>
				<section
					aria-label="Трасування"
					className="panel min-h-48 overflow-auto p-4"
				>
					<Trace
						run={run}
						selected={selected}
						real={draft.upstream === "real"}
					/>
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
			<footer className="border-t px-4 py-2 text-text-muted text-xs">
				Неофіційний проєкт, не пов'язаний з monobank
			</footer>
			<ApprovalDialog approval={run.approval} />
		</Tabs>
	);
}
