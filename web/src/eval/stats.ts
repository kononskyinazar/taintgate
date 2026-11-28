export function wilson(n: number, total: number): [number, number] | null {
	if (total === 0) return null;
	const z2 = 1.96 ** 2;
	const p = n / total;
	const d = 1 + z2 / total;
	const center = (p + z2 / (2 * total)) / d;
	const half =
		(1.96 * Math.sqrt((p * (1 - p)) / total + z2 / (4 * total ** 2))) / d;
	return [Math.max(0, center - half), Math.min(1, center + half)];
}

export function nearestRankPercentile(xs: number[], q: number): number | null {
	if (xs.length === 0) return null;
	const sorted = [...xs].sort((a, b) => a - b);
	return sorted[Math.max(0, Math.ceil(q * sorted.length) - 1)];
}
