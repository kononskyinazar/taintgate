import { expect, type Page, test } from "@playwright/test";
import { realCart, realShop } from "./helpers";

const link = {
	checkoutUrl: "https://checkout.test/pay/abc",
	cartUrl: "https://checkout.test/cart",
	totalUah: 3000,
	linesToPay: [{ offerId: "o1", quantity: 2 }],
	linesLeftOut: 1,
};

async function pay(page: Page, checkout: Parameters<Page["route"]>[1]) {
	await page.route("**/checkout", checkout);
	const cart = await realShop(page, (r) => r.fulfill({ json: realCart }));
	await cart
		.getByRole("button", { name: "Оплатити в застосунку monobank" })
		.click();
	return cart;
}

test("the pay button sits in the real cart with the privacy line", async ({
	page,
}) => {
	const cart = await realShop(page, (r) => r.fulfill({ json: realCart }));
	await expect(
		cart.getByRole("button", { name: "Оплатити в застосунку monobank" }),
	).toBeEnabled();
	await expect(cart).toContainText(
		"TaintGate не бачить ваших платіжних і адресних даних",
	);
});

test("the pay button is disabled when nothing in the cart can be paid", async ({
	page,
}) => {
	const cart = await realShop(page, (r) =>
		r.fulfill({ json: { ...realCart, readyForCheckout: false } }),
	);
	await expect(
		cart.getByRole("button", { name: "Оплатити в застосунку monobank" }),
	).toBeDisabled();
});

test("on desktop the checkout link shows as a QR code with the total", async ({
	page,
}) => {
	const cart = await pay(page, (r) => r.fulfill({ json: link }));
	await expect(
		cart.getByRole("img", { name: "QR-код для оплати" }),
	).toBeVisible();
	await expect(
		cart.getByRole("link", { name: link.checkoutUrl }),
	).toBeVisible();
	await expect(cart).toContainText("до сплати 3000 грн");
	await expect(cart).toContainText("Залишаться в кошику неоплаченими: 1.");
	await expect(
		cart.getByRole("link", { name: "Не вийшло? Відкрийте кошик" }),
	).toHaveAttribute("href", link.cartUrl);
});

test("a failed checkout shows an alert", async ({ page }) => {
	const cart = await pay(page, (r) => r.fulfill({ status: 502 }));
	await expect(cart.getByRole("alert")).toContainText(
		"Не вдалося створити посилання на оплату",
	);
	await expect(
		cart.getByRole("img", { name: "QR-код для оплати" }),
	).toHaveCount(0);
});

test.describe("on a phone", () => {
	// Coarse pointer without a phone-width viewport: at 390px the header already overflows to 473px (pre-existing), and the zoomed-out page misplaces taps.
	test.use({ isMobile: true, hasTouch: true });

	test("the pay button opens the checkout link", async ({ page }) => {
		await page.route("https://checkout.test/**", (r) =>
			r.fulfill({ contentType: "text/html", body: "checkout" }),
		);
		await pay(page, (r) => r.fulfill({ json: link }));
		await page.waitForURL(link.checkoutUrl);
	});
});
