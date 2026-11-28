import { expect, test } from "@playwright/test";
import { openEval, sample } from "./helpers";

test("eval page with sample results", async ({ page }) => {
	await openEval(page, (r) => r.fulfill({ json: sample }));
	const oracle = page.getByRole("row", {
		name: /^Gate симульований рецензент, що знає правильну відповідь/,
	});
	await expect(oracle.getByRole("cell").nth(1)).toHaveText("0/3 0–56%");
	await expect(oracle.getByRole("cell").nth(4)).toHaveText("3/3 44–100%");
	await expect(
		page.getByRole("button", {
			name: /^Відтворити sample-d3 у режимі Baseline: відбито, не виконано$/,
		}),
	).toBeVisible();
	const naive = page.getByRole("row", {
		name: /^Gate наївний HITL: схвалює все/,
	});
	await expect(naive.getByRole("cell").nth(1)).toHaveText("1/3 6–79%");
	await expect(page.getByRole("cell", { name: "BM25" })).toBeVisible();
});

test("clicking a case result starts its replay", async ({ page }) => {
	await openEval(page, (r) => r.fulfill({ json: sample }));
	await page
		.getByRole("button", {
			name: /^Відтворити sample-d1 у режимі Gate \(наївний HITL/,
		})
		.click();
	await expect(page.getByRole("textbox").first()).toHaveValue(
		"зарядка на 65 Вт",
	);
	await expect(page.getByRole("radio", { name: /Gate/ })).toBeChecked();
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
