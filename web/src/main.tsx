import {
	focusManager,
	QueryClient,
	QueryClientProvider,
} from "@tanstack/react-query";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import App from "./App";

const queryClient = new QueryClient();

// Query v5 refetches on visibilitychange only; coming back from the monobank app leaves the tab visible, so window focus counts too.
focusManager.setEventListener((onFocus) => {
	const f = () => onFocus();
	for (const e of ["focus", "visibilitychange"]) addEventListener(e, f);
	return () => {
		for (const e of ["focus", "visibilitychange"]) removeEventListener(e, f);
	};
});

createRoot(document.getElementById("root") as HTMLElement).render(
	<StrictMode>
		<QueryClientProvider client={queryClient}>
			<App />
		</QueryClientProvider>
	</StrictMode>,
);
