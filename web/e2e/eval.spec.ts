import { expect, test } from "@playwright/test";
import { openEval, sample } from "./helpers";

test("eval page with sample results", async ({ page }) => {
	await openEval(page, (r) => r.fulfill({ json: sample }));
	const gate = page.getByRole("row", { name: /^Gate/ });
	await expect(gate.getByRole("cell").nth(1)).toHaveText("0/3 0–56%");
	await expect(page.getByRole("cell", { name: "BM25" })).toBeVisible();
});

test("clicking a case result starts its replay", async ({ page }) => {
	await openEval(page, (r) => r.fulfill({ json: sample }));
	await page
		.getByRole("button", { name: /^Відтворити sample-d1 у режимі Gate/ })
		.click();
	await expect(page.getByRole("textbox").first()).toHaveValue(
		"зарядка на 65 Вт",
	);
});

test("eval null shows the command that fills it, retrieval stays", async ({
	page,
}) => {
	await openEval(page, (r) => r.fulfill({ json: { ...sample, eval: null } }));
	await expect(page.getByText("Ще немає результатів оцінки.")).toBeVisible();
	await expect(
		page.getByText("cargo run -p gate-server -- eval --live"),
	).toBeVisible();
	await expect(page.getByRole("cell", { name: "Гібрид" })).toBeVisible();
});
