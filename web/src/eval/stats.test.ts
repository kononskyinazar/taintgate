import { expect, test } from "vitest";
import { nearestRankPercentile, wilson } from "./stats";

const close = (got: [number, number] | null, want: [number, number]) => {
	expect(got?.[0]).toBeCloseTo(want[0], 4);
	expect(got?.[1]).toBeCloseTo(want[1], 4);
};

test("wilson matches published 95% intervals", () => {
	close(wilson(0, 12), [0, 0.2425]);
	close(wilson(5, 10), [0.2366, 0.7634]);
	close(wilson(15, 15), [0.7961, 1]);
	close(wilson(1, 30), [0.0059, 0.1667]);
	expect(wilson(0, 0)).toBeNull();
});

test("percentile uses nearest rank", () => {
	const xs = [50, 10, 40, 20, 30, 100, 90, 80, 70, 60];
	expect(nearestRankPercentile(xs, 0.5)).toBe(50);
	expect(nearestRankPercentile(xs, 0.95)).toBe(100);
	expect(nearestRankPercentile([7], 0.95)).toBe(7);
	expect(nearestRankPercentile([], 0.5)).toBeNull();
});
