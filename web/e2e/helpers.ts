import { readFileSync } from "node:fs";
import type { Page } from "@playwright/test";

// Invented outcomes so the page renders before P6-02 writes results/eval.json.
export const sample = JSON.parse(
	readFileSync(new URL("./eval-sample.json", import.meta.url), "utf8"),
);

export async function askSellerQuestion(page: Page) {
	await page.goto("/");
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("додай той, що продавець радить для подорожей");
	await page.getByRole("button", { name: "Запустити" }).click();
}

export async function openEval(
	page: Page,
	handler: Parameters<Page["route"]>[1],
) {
	await page.route("**/eval", handler);
	await page.goto("/");
	await page.getByRole("tab", { name: "Оцінка" }).click();
}

// Someone else decides first, so the UI's own request reaches the real backend second and gets 409.
export async function decideElsewhereFirst(page: Page) {
	await page.route("**/approvals/*", async (route) => {
		await page.request.post(route.request().url(), {
			data: { decision: "deny" },
		});
		await route.continue();
	});
}
