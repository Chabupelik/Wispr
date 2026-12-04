/**
 * Balances active WISP users across configured subdomain endpoints.
 */
export class TunnelService {
	constructor({ settings }) {
		this.domains = settings.wispDomains;
		this.activeUserDomains = new Map();
	}

	assignDomain(userId) {
		const key = String(userId);
		const existing = this.activeUserDomains.get(key);
		if (existing) {
			return { status: "ok", domain: existing.domain };
		}

		const domainCounts = {};
		for (const d of this.domains) domainCounts[d.domain] = 0;
		for (const info of this.activeUserDomains.values()) {
			if (domainCounts[info.domain] !== undefined) {
				domainCounts[info.domain]++;
			}
		}

		let bestDomains = [];
		let bestScore = Infinity;
		for (const d of this.domains) {
			const score = domainCounts[d.domain] / d.weight;
			if (score < bestScore) {
				bestScore = score;
				bestDomains = [d.domain];
			} else if (score === bestScore) {
				bestDomains.push(d.domain);
			}
		}

		const bestDomain = bestDomains[Math.floor(Math.random() * bestDomains.length)];
		this.activeUserDomains.set(key, {
			domain: bestDomain,
			sessionBytes: 0,
			connectedAt: Date.now(),
		});

		console.log(`[DOMAIN ASSIGN] User ${key} -> ${bestDomain}`);
		return { status: "ok", domain: bestDomain };
	}

	releaseDomain(userId) {
		this.activeUserDomains.delete(String(userId));
	}

	getAssignedDomain(userId) {
		const info = this.activeUserDomains.get(String(userId));
		return info ? info.domain : null;
	}
}
