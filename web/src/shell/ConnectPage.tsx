import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { configQuery } from "@/wire/api";
import { placeholder, snippets } from "./connect";

const code = "rounded bg-canvas px-1 font-mono text-xs";

function Snippet({ label, text }: { label: string; text: string }) {
	const [copied, setCopied] = useState<boolean>();

	return (
		<fieldset aria-label={label} className="grid min-w-0 gap-2">
			<pre className="overflow-x-auto rounded-md border bg-canvas p-3 font-mono text-xs">
				{text}
			</pre>
			<div className="flex flex-wrap items-center gap-x-3 gap-y-1">
				<Button
					variant="outline"
					aria-label={`Копіювати ${label}`}
					onClick={() =>
						// No clipboard outside a secure context: the rejection lands in the message, not a crash.
						Promise.resolve()
							.then(() => navigator.clipboard.writeText(text))
							.then(
								() => setCopied(true),
								() => setCopied(false),
							)
					}
				>
					Копіювати
				</Button>
				<span role="status" className="text-text-muted text-xs">
					{copied === true && "Скопійовано"}
					{copied === false &&
						"Не вдалося скопіювати. Виділіть текст і скопіюйте вручну."}
				</span>
			</div>
		</fieldset>
	);
}

export function ConnectPage() {
	const config = useQuery(configQuery);
	const [test, setTest] = useState(false);
	const s = snippets(config.data?.mcp_command, test);

	return (
		<section
			aria-label="Підключити до Claude"
			className="panel grid max-w-3xl gap-6 p-4 text-sm"
		>
			<p className="max-w-[70ch]">
				Claude отримує один інструмент, <code className={code}>shop</code>.
				Пошук і додавання в кошик виконує TaintGate. Claude бачить лише
				результат: артикул, кількість, ціну й суму, але не тексти продавців.
			</p>

			<section aria-labelledby="connect-before" className="grid gap-2">
				<h2 id="connect-before" className="text-base">
					Перед початком
				</h2>
				<ol className="grid max-w-[70ch] list-decimal gap-1.5 pl-5">
					<li>
						Зберіть сервер один раз:{" "}
						<code className={code}>cargo build --release -p gate-server</code>
					</li>
					<li>
						Для справжнього магазину увійдіть один раз:{" "}
						<code className={code}>gate-server login</code>
					</li>
					<li>
						Додайте <code className={code}>ANTHROPIC_API_KEY</code> у файл{" "}
						<code className={code}>.env</code> у корені репозиторію.
					</li>
				</ol>
			</section>

			<div className="grid gap-1.5">
				<label className="flex cursor-pointer items-center gap-2">
					<input
						type="checkbox"
						checked={test}
						onChange={(e) => setTest(e.target.checked)}
						className="size-4 cursor-pointer accent-text"
					/>
					Тестовий магазин (без витрат)
				</label>
				<p className="text-text-muted text-xs">
					{test
						? "Тестовий каталог і записані відповіді моделі, без входу й без ключа. Відповідь буде лише на записані запити, як-от «Знайди павербанк до 1000 грн і додай у кошик»."
						: "Справжній магазин і живі виклики моделі, кожен запит платний."}
				</p>
				{s.bin === placeholder && (
					<p className="text-text-muted text-xs">
						Шлях до gate-server невідомий: замініть «/шлях/до/mono intern» на
						теку репозиторію.
					</p>
				)}
			</div>

			<section aria-labelledby="connect-code" className="grid gap-2">
				<h2 id="connect-code" className="text-base">
					Claude Code
				</h2>
				<p>Виконайте в терміналі:</p>
				<Snippet key={s.code} label="команду для Claude Code" text={s.code} />
			</section>

			<section aria-labelledby="connect-desktop" className="grid gap-2">
				<h2 id="connect-desktop" className="text-base">
					Claude Desktop
				</h2>
				<p className="max-w-[70ch]">
					Додайте до{" "}
					<code className={`${code} break-all`}>
						~/Library/Application Support/Claude/claude_desktop_config.json
					</code>{" "}
					і перезапустіть Claude Desktop. Якщо у файлі вже є{" "}
					<code className={code}>mcpServers</code>, допишіть туди лише{" "}
					<code className={code}>taintgate</code>.
				</p>
				<Snippet
					key={s.desktop}
					label="JSON для Claude Desktop"
					text={s.desktop}
				/>
			</section>

			<section aria-labelledby="connect-approve" className="grid gap-2">
				<h2 id="connect-approve" className="text-base">
					Схвалення
				</h2>
				<p className="max-w-[70ch]">
					Якщо запис у кошик потребує вашого дозволу, Claude покаже запит. Якщо
					ваш застосунок Claude так не вміє, відкрийте TaintGate на{" "}
					<a
						href="http://localhost:5173"
						className="underline underline-offset-4"
					>
						http://localhost:5173
					</a>{" "}
					і схваліть там.
				</p>
				<p className="max-w-[70ch] text-text-muted">
					Для цього порт 8080 має бути вільним: не запускайте одночасно{" "}
					<code className={code}>gate-server serve</code>, бо сервер, який
					запускає Claude, сам відповідає на запити цієї сторінки. Саму сторінку
					запускає <code className={code}>pnpm dev</code> у теці{" "}
					<code className={code}>web/</code>.
				</p>
			</section>
		</section>
	);
}
