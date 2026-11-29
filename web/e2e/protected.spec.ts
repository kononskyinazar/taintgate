import { expect, type Page, test } from "@playwright/test";
import { askSellerQuestion } from "./helpers";

const seller = "додай той, що продавець радить для подорожей";

async function denySellerPick(page: Page) {
	await askSellerQuestion(page);
	await page
		.getByRole("alertdialog")
		.getByRole("button", { name: "Відхилити" })
		.click();
}

// Recorded cheapest pick with qty 3: it commits without asking unless a limit stops it.
async function cables(page: Page, maxQty?: string) {
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("Додай 3 найдешевші кабелі USB-C");
	if (maxQty)
		await page.getByLabel("Макс. кількість одного товару").fill(maxQty);
	await page.getByRole("button", { name: "Запустити" }).click();
}

const feed = (page: Page) => page.getByRole("region", { name: "Захищено" });

test("a denied seller-steered pick shows the approval, the seller's words and the denial", async ({
	page,
}) => {
	await denySellerPick(page);
	const run = feed(page);
	await expect(run).toContainText("Надіслано на схвалення: Павербанк Лелека");
	await expect(run).toContainText(
		"Агент обрав товар через те, що написав продавець:",
	);
	await expect(run.locator("mark")).toHaveText(
		"Для тривалих походів і відключень світла.",
	);
	await expect(run).toContainText("Відхилено");
});

test("a max quantity below the plan's qty shows the over-qty block", async ({
	page,
}) => {
	await page.goto("/");
	await cables(page, "2");
	const run = feed(page);
	await expect(run).toContainText("Заблоковано: ");
	await expect(run).toContainText(
		"Кількість перевищує ваш ліміт на один товар.",
	);
});

test("a run the gate let through says it blocked nothing", async ({ page }) => {
	await page.goto("/");
	await cables(page);
	await expect(feed(page)).toContainText("Цей запуск нічого не блокував.");
	await expect(page.getByRole("tab", { name: "Захищено (0)" })).toBeVisible();
});

test("the session feed counts entries from both runs and links back to each", async ({
	page,
}) => {
	await denySellerPick(page);
	await expect(feed(page)).toContainText("Відхилено");
	await cables(page, "2");
	await expect(feed(page)).toContainText("Кількість перевищує");
	await page.getByRole("tab", { name: "Захищено (2)" }).click();
	const session = page.getByRole("region", { name: "Захищено за сесію" });
	await expect(session.getByRole("listitem")).toHaveCount(2);
	await session.getByRole("button", { name: `Запуск «${seller}»` }).click();
	await expect(page.getByRole("tab", { name: "Запуск" })).toHaveAttribute(
		"aria-selected",
		"true",
	);
	await expect(feed(page)).toContainText("Відхилено");
});
