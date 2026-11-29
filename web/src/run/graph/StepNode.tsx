import { Handle, type Node, type NodeProps, Position } from "@xyflow/react";
import { OriginPill, originOf } from "@/components/OriginPill";
import { type GraphNode, type NodeStatus, summary } from "../derive";

export type StepNodeType = Node<GraphNode & { selected: boolean }, "step">;

const label: Record<NodeStatus, string> = {
	pending: "очікує",
	running: "виконується",
	awaiting: "чекає схвалення",
	blocked: "заблоковано",
	done: "виконано",
	failed: "помилка",
	skipped: "не виконано",
};

const tone: Record<NodeStatus, string> = {
	pending: "border-dashed text-text-muted",
	running: "border-origin-user text-origin-user-fg",
	awaiting: "border-origin-approved text-origin-approved-fg",
	blocked: "border-origin-untrusted text-origin-untrusted-fg",
	done: "text-text-muted",
	failed: "border-origin-untrusted text-origin-untrusted-fg",
	skipped: "border-dashed text-text-muted",
};

// Handles only anchor edges; nothing is connectable, so they stay invisible.
const hidden = { opacity: 0 };

export function StepNode({ data }: NodeProps<StepNodeType>) {
	const { step, status, value, selected } = data;
	const pulse = status === "blocked" && step.op === "call_write";
	return (
		<button
			type="button"
			aria-pressed={selected}
			className={`flex w-60 flex-col items-start gap-1.5 rounded-lg border bg-surface px-3 py-2.5 text-left ${tone[status]} ${selected ? "ring-2 ring-text ring-offset-2 ring-offset-canvas" : ""} ${pulse ? "gate-pulse" : ""}`}
		>
			<Handle type="target" position={Position.Top} style={hidden} />
			<Handle
				id="side-in"
				type="target"
				position={Position.Right}
				style={hidden}
			/>
			<span className="flex w-full items-baseline justify-between gap-2 text-xs">
				<span className="font-mono text-text-muted">
					{"tool" in step ? step.tool : step.op}
				</span>
				<span>{label[status]}</span>
			</span>
			<span className="font-mono text-sm text-text">{step.var}</span>
			{value && (
				<OriginPill origin={originOf(value.sources)}>
					{summary(value.value, 28)}
				</OriginPill>
			)}
			<Handle type="source" position={Position.Bottom} style={hidden} />
			<Handle
				id="side-out"
				type="source"
				position={Position.Right}
				style={hidden}
			/>
		</button>
	);
}
