import { mutationOptions, queryOptions } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { z } from "zod";
import type { NewRun } from "@/gen/NewRun";
import { deriveRun, type Run } from "@/run/derive";
import { evalResponse, event, runResponse } from "./schema";

export type RunEvent = z.infer<typeof event>;
export type { NewRun };

/** POST /approvals answered 409: the id is unknown, already decided, or its run timed out. */
export class StaleApproval extends Error {}

/** POST /runs answered 400; the message is the server's own Ukrainian explanation. */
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
	if (!res.ok) throw new Error(`${url}: ${res.status}`, { cause: res.status });
	return res;
}

export const evalQuery = queryOptions({
	queryKey: ["eval"],
	queryFn: async () => evalResponse.parse(await (await call("/eval")).json()),
});

export const startRun = mutationOptions({
	mutationFn: async (run: NewRun) =>
		runResponse.parse(await (await call("/runs", run)).json()).id,
});

export const decide = mutationOptions({
	mutationFn: async (d: { id: string; decision: "approve" | "deny" }) => {
		await call(`/approvals/${d.id}`, { decision: d.decision }).catch((e) => {
			throw e instanceof Error && e.cause === 409 ? new StaleApproval() : e;
		});
	},
});

export type Stream = "open" | "lost" | "closed" | "protocol";

export function useRun(id: string | undefined) {
	const [run, setRun] = useState<Run>(() => deriveRun([]));
	const [stream, setStream] = useState<Stream>("open");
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
			const e = event.safeParse(JSON.parse(m.data));
			if (!e.success) return fail();
			events.push(e.data);
			// deriveRun parses the inner shapes (products, cart, write args, telemetry) and throws on a mismatch.
			try {
				setRun(deriveRun(events));
			} catch {
				return fail();
			}
			// The server closes the stream when the run ends; left open, EventSource reconnects forever.
			if (e.data.type === "run_finished" || e.data.type === "run_failed")
				source.close();
		};
		return () => source.close();
	}, [id]);
	return { run, stream };
}
