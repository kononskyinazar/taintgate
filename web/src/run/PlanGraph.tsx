import "@xyflow/react/dist/base.css";
import { type Edge, ReactFlow } from "@xyflow/react";
import type { Run } from "./derive";
import { StepNode, type StepNodeType } from "./graph/StepNode";

const nodeTypes = { step: StepNode };

export function PlanGraph({
	nodes,
	edges,
	selected,
	onSelect,
}: Pick<Run, "nodes" | "edges"> & {
	selected: number | undefined;
	onSelect: (step: number) => void;
}) {
	const flowNodes: StepNodeType[] = nodes.map((n, index) => ({
		id: String(index),
		type: "step",
		position: { x: 0, y: index * 140 },
		data: { ...n, selected: index === selected },
	}));
	const flowEdges: Edge[] = edges.map((e, i) => {
		// A skip edge drawn straight down would cut through the steps between; route it around the right side.
		const skip = e.to - e.from > 1;
		const alarm =
			e.origin === "untrusted" && nodes[e.to].step.op === "call_write";
		return {
			id: String(i),
			source: String(e.from),
			target: String(e.to),
			sourceHandle: skip ? "side-out" : undefined,
			targetHandle: skip ? "side-in" : undefined,
			type: skip ? "smoothstep" : "default",
			style: {
				stroke: e.origin ? `var(--origin-${e.origin})` : "var(--text-muted)",
				strokeWidth: alarm ? 3 : 1.5,
				strokeDasharray: e.origin ? undefined : "4 4",
			},
		};
	});
	return (
		<ReactFlow
			nodes={flowNodes}
			edges={flowEdges}
			nodeTypes={nodeTypes}
			// The button's own click, keyboard Enter/Space included, bubbles up to here.
			onNodeClick={(_, node) => onSelect(Number(node.id))}
			fitView
			fitViewOptions={{ maxZoom: 1 }}
			nodesDraggable={false}
			nodesConnectable={false}
			nodesFocusable={false}
			edgesFocusable={false}
			elementsSelectable={false}
		/>
	);
}
