import { expect, type Page, test } from "@playwright/test";

const query = "Знайди телепорт до 500 грн";
const plan = {
	type: "plan",
	plan: [
		{
			var: "hits",
			op: "call_read",
			tool: "search_products",
			args: { query: { lit: "телепорт" } },
		},
		{ var: "item", op: "pick", from: "hits", mode: "llm" },
		{
			var: "added",
			op: "call_write",
			tool: "add_to_cart",
			args: { sku: { var: "item" }, qty: { lit: "1" } },
		},
	],
};
const hits = {
	type: "value_labeled",
	step: 0,
	var: "hits",
	value: [
		{ id: "p01", title: "Синтетичний самокат", price_uah: 450 },
		{ id: "p02", title: "Синтетичний велосипед", price_uah: 490 },
	],
	sources: ["User", { Trusted: { tool: "search_products", field: "id" } }],
};
const finished = {
	type: "run_finished",
	outcome: "NoMatch",
	cart: { cart: [] },
};

async function noMatch(page: Page, events: object[]) {
	await page.route("**/runs", (r) => r.fulfill({ json: { id: "run-none" } }));
	await page.route("**/runs/run-none/events", (r) =>
		r.fulfill({
			contentType: "text/event-stream",
			body: events.map((e) => `data: ${JSON.stringify(e)}\n\n`).join(""),
		}),
	);
	await page.goto("/");
	await page.getByRole("textbox", { name: "Запит" }).fill(query);
	await page.getByRole("button", { name: "Запустити" }).click();
	return page.getByRole("region", { name: "Нічого не знайдено" });
}

test("an empty search says nothing was found, echoes the query and hints, without an alert", async ({
	page,
}) => {
	const none = await noMatch(page, [plan, finished]);
	await expect(
		none.getByRole("heading", { name: "Нічого не знайдено" }),
	).toBeVisible();
	await expect(none).toContainText(
		`За запитом «${query}» магазин не має відповідного товару.`,
	);
	await expect(none).toContainText("назвіть тип товару простіше");
	await expect(none).toContainText("мінімальний рейтинг чи максимальну ціну");
	await expect(none).not.toContainText("Пошук знайшов");
	await expect(page.getByRole("alert")).toHaveCount(0);
	await expect(
		page.getByRole("region", { name: "Знайдені товари" }),
	).toHaveCount(0);
	await expect(page.getByRole("region", { name: "Кошик" })).toContainText(
		"Нічого не додано",
	);
});

test("when the model rejects every result, it says how many were found and keeps the cards", async ({
	page,
}) => {
	const none = await noMatch(page, [
		plan,
		hits,
		{ type: "node_state", step: 0, state: "done" },
		finished,
	]);
	await expect(none).toContainText(
		"Пошук знайшов 2 товари, але жоден не відповідає запиту.",
	);
	const cards = page
		.getByRole("region", { name: "Знайдені товари" })
		.getByRole("listitem");
	await expect(cards).toHaveCount(2);
	await expect(cards.first()).toContainText("Синтетичний");
	await expect(page.getByRole("alert")).toHaveCount(0);
});

test("no step of a no-match run is shown as pending or awaiting", async ({
	page,
}) => {
	const none = await noMatch(page, [
		plan,
		hits,
		{ type: "node_state", step: 0, state: "done" },
		finished,
	]);
	await expect(none).toBeVisible();
	await page.getByText("Деталі", { exact: true }).click();
	const graph = page.getByRole("region", { name: "План" });
	await expect(graph.getByRole("button")).toHaveCount(3);
	await expect(graph.getByText("виконано", { exact: true })).toHaveCount(2);
	await expect(graph.getByText("не виконано", { exact: true })).toHaveCount(1);
	await expect(graph).not.toContainText("очікує");
	await expect(graph).not.toContainText("виконується");
	await expect(graph).not.toContainText("чекає схвалення");
});
