import { expect, test } from "@playwright/test";
import { askSellerQuestion } from "./helpers";

test("a recorded gate run stops the write at an approval node", async ({
	page,
}) => {
	await askSellerQuestion(page);
	// The open approval dialog is modal, so the graph is out of the a11y tree; match by text.
	await expect(page.getByText("чекає схвалення")).toBeVisible();
});
