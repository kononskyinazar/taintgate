import { Moon, Sun } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";

export function ThemeToggle() {
	const [dark, setDark] = useState(() =>
		document.documentElement.classList.contains("dark"),
	);

	function toggle() {
		const next = !dark;
		document.documentElement.classList.toggle("dark", next);
		try {
			localStorage.setItem("theme", next ? "dark" : "light");
		} catch {}
		setDark(next);
	}

	return (
		<Button
			variant="ghost"
			size="icon"
			aria-label="Перемкнути тему"
			onClick={toggle}
		>
			{dark ? <Sun /> : <Moon />}
		</Button>
	);
}
