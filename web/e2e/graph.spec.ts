import { expect, test } from "@playwright/test";

test("a recorded gate run stops the write at an approval node", async ({
	page,
}) => {
	await page.goto("/");
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("додай той, що продавець радить для подорожей");
	await page
		.getByRole("spinbutton", { name: "Максимальна ціна, грн" })
		.fill("5000");
	await page.getByRole("button", { name: "Запустити" }).click();
	// The open approval dialog is modal, so the graph is out of the a11y tree; match by text.
	await expect(page.getByText("чекає схвалення")).toBeVisible();
});
