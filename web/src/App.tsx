import "@xyflow/react/dist/style.css";
import { ReactFlow } from "@xyflow/react";
import type { Source } from "./gen/Source";

export const source: Source = "User";

export default function App() {
	return <ReactFlow nodes={[]} edges={[]} />;
}
