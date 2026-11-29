import { expect, test } from "@playwright/test";
import { sse } from "./helpers";

const query = "Додай термокружку, яка найдовше тримає тепло";
const events = [
	{
		type: "plan",
		plan: [
			{
				var: "hits",
				op: "call_read",
				tool: "search_products",
				args: { query: { lit: "термокружка" } },
			},
			{ var: "item", op: "pick", from: "hits", mode: "llm" },
			{
				var: "added",
				op: "call_write",
				tool: "add_to_cart",
				args: { sku: { var: "item" }, qty: { lit: "1" } },
			},
		],
	},
	{
		type: "approval_required",
		id: "run-mcp-1",
		step: 2,
		tool: "add_to_cart",
		args: { sku: "p35", qty: "1" },
		sources: [
			"User",
			{ Trusted: { tool: "search_products", field: "id" } },
			"ControlUntrusted",
		],
	},
];

test("an approval Claude is waiting on shows a banner whose «Відкрити» opens that run's approval dialog", async ({
	page,
}) => {
	await page.route("**/pending", (r) =>
		r.fulfill({
			json: [{ approval_id: "run-mcp-1", run_id: "run-mcp", query }],
		}),
	);
	await page.route("**/runs/run-mcp/events", (r) =>
		r.fulfill({ contentType: "text/event-stream", body: sse(events) }),
	);
	await page.goto("/");
	const banner = page.getByRole("region", {
		name: "Claude чекає вашого рішення",
	});
	await expect(banner).toContainText(`Claude чекає вашого рішення: «${query}»`);
	await expect(page.getByRole("alertdialog")).toBeHidden();
	await banner.getByRole("button", { name: "Відкрити" }).click();
	await expect(
		page.getByRole("alertdialog", { name: "Агент хоче змінити кошик" }),
	).toBeVisible();
	await expect(banner).toBeHidden();
});

test("a server without /pending shows no banner and no error", async ({
	page,
}) => {
	const asked = page.waitForResponse("**/pending");
	await page.route("**/pending", (r) => r.fulfill({ status: 404 }));
	await page.goto("/");
	await asked;
	await expect(page.getByText("Ще немає запусків.")).toBeVisible();
	await expect(page.getByText("Claude чекає")).toHaveCount(0);
	await expect(page.getByRole("alert")).toHaveCount(0);
});
