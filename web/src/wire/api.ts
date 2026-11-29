import {
	mutationOptions,
	queryOptions,
	useQueryClient,
} from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { z } from "zod";
import type { NewRun } from "@/gen/NewRun";
import { deriveRun, type Run } from "@/run/derive";
import {
	cartResponse,
	checkoutResponse,
	configResponse,
	evalResponse,
	event,
	pendingResponse,
	runResponse,
} from "./schema";

export type RunEvent = z.infer<typeof event>;
export type { NewRun };

export class StaleApproval extends Error {}

export class BadRequest extends Error {}

async function call(url: string, body?: object) {
	const res = await fetch(
		url,
		body && {
			method: "POST",
			headers: { "content-type": "application/json" },
			body: JSON.stringify(body),
		},
	);
	if (res.status === 400) throw new BadRequest(await res.text());
	if (res.status === 409) throw new StaleApproval();
	if (!res.ok) throw new Error(`${url}: ${res.status}`);
	return res;
}

export const evalQuery = queryOptions({
	queryKey: ["eval"],
	queryFn: async () => evalResponse.parse(await (await call("/eval")).json()),
});

export const configQuery = queryOptions({
	queryKey: ["config"],
	queryFn: async () =>
		configResponse.parse(await (await call("/config")).json()),
});

/** Approvals waiting in runs started over MCP. An older server has no /pending; its error just means no banner. */
export const pendingQuery = queryOptions({
	queryKey: ["pending"],
	queryFn: async () =>
		pendingResponse.parse(await (await call("/pending")).json()),
	refetchInterval: 3000,
	retry: false,
});

export const cartQuery = queryOptions({
	queryKey: ["cart"],
	queryFn: async () => cartResponse.parse(await (await call("/cart")).json()),
});

export const checkout = mutationOptions({
	mutationFn: async () =>
		checkoutResponse.parse(await (await call("/checkout", {})).json()),
});

export const startRun = mutationOptions({
	mutationFn: async (run: NewRun) =>
		runResponse.parse(await (await call("/runs", run)).json()).id,
});

export const decide = mutationOptions({
	mutationFn: async (d: { id: string; decision: "approve" | "deny" }) => {
		await call(`/approvals/${d.id}`, { decision: d.decision });
	},
});

export type Stream = "open" | "lost" | "closed" | "protocol";

export function useRun(id: string | undefined) {
	const [run, setRun] = useState<Run>(() => deriveRun([]));
	const [stream, setStream] = useState<Stream>("open");
	const client = useQueryClient();
	useEffect(() => {
		setRun(deriveRun([]));
		setStream("open");
		if (!id) return;
		const events: RunEvent[] = [];
		const source = new EventSource(`/runs/${id}/events`);
		// EventSource retries on its own and the server resumes from Last-Event-ID; CLOSED means it gave up.
		source.onerror = () =>
			setStream(source.readyState === EventSource.CLOSED ? "closed" : "lost");
		source.onopen = () => setStream("open");
		const fail = () => {
			source.close();
			setStream("protocol");
		};
		source.onmessage = (m) => {
			try {
				const e = event.parse(JSON.parse(m.data));
				events.push(e);
				setRun(deriveRun(events));
				if (e.type === "write_committed" || e.type === "run_finished")
					client.invalidateQueries({ queryKey: cartQuery.queryKey });
				// The server closes the stream when the run ends; left open, EventSource reconnects forever.
				if (e.type === "run_finished" || e.type === "run_failed")
					source.close();
			} catch {
				fail();
			}
		};
		return () => source.close();
	}, [id, client]);
	return { run, stream };
}
