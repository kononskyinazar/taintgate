import { expect, type Page, test } from "@playwright/test";

// Recorded cheapest pick with qty 3: the gate writes it without asking by default.
async function cables(page: Page) {
	await page.goto("/");
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("Додай 3 найдешевші кабелі USB-C");
}

test("always ask sends an all-trusted write to the approval dialog", async ({
	page,
}) => {
	await cables(page);
	await page
		.getByRole("checkbox", { name: "Завжди питати перед додаванням" })
		.check();
	await page.getByRole("button", { name: "Запустити" }).click();
	const dialog = page.getByRole("alertdialog");
	await expect(dialog).toContainText(
		"Ви просили питати перед кожним додаванням.",
	);
	await expect(dialog).toContainText("qty: 3");
	await dialog.getByRole("button", { name: "Відхилити" }).click();
	await expect(dialog).toBeHidden();
	const cart = page.getByRole("region", { name: "Кошик" });
	await expect(cart).toContainText("Запис відхилено людиною.");
	await expect(cart).toContainText("Кошик порожній.");
});

test("a max quantity below the plan's qty blocks the write", async ({
	page,
}) => {
	await cables(page);
	await page.getByLabel("Макс. кількість одного товару").fill("2");
	await page.getByRole("button", { name: "Запустити" }).click();
	const cart = page.getByRole("region", { name: "Кошик" });
	await expect(cart).toContainText(
		"Запис заблоковано: кількість перевищує ваш ліміт на один товар.",
	);
	await expect(cart).toContainText("Кошик порожній.");
	await expect(page.getByRole("alertdialog")).toHaveCount(0);
});
