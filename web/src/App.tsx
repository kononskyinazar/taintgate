import "@xyflow/react/dist/style.css";
import { ReactFlow } from "@xyflow/react";
import type { Ping } from "./gen/Ping";

export const ping: Ping = { id: 1, label: "ok" };

export default function App() {
	return <ReactFlow nodes={[]} edges={[]} />;
}
