/**
 * Aggregates per-user session byte counters and periodically flushes deltas to Redis.
 */
export class TrafficService {
	constructor({ redis }) {
		this.redis = redis;
		this.counters = new Map();
		this.flushTimer = null;
	}

	start() {
		if (this.flushTimer) return;
		this.flushTimer = setInterval(() => {
			this.flushAll();
		}, 5000);
		if (this.flushTimer.unref) this.flushTimer.unref();
	}

	resetSession(userId) {
		const key = String(userId);
		const existing = this.counters.get(key);
		if (existing) {
			existing.session = 0;
		} else {
			this.counters.set(key, { session: 0, delta: 0 });
		}
	}

	addBytes(userId, bytesLen) {
		const tc = this.counters.get(String(userId));
		if (tc) {
			tc.session += bytesLen;
			tc.delta += bytesLen;
		}
	}

	getSessionBytes(userId) {
		const tc = this.counters.get(String(userId));
		return tc ? tc.session : 0;
	}

	async getTotalBytes(userId) {
		const raw = await this.redis.get(`traffic:${userId}:total`).catch(() => null);
		return Number.parseInt(raw || "0", 10);
	}

	async flushUser(userId) {
		const tc = this.counters.get(String(userId));
		if (!tc || tc.delta <= 0) return;
		const delta = tc.delta;
		tc.delta = 0;
		await this.redis.incrBy(`traffic:${userId}:total`, delta).catch(() => {});
	}

	async flushAll() {
		for (const [userId, counter] of this.counters.entries()) {
			if (counter.delta > 0) {
				const delta = counter.delta;
				counter.delta = 0;
				try {
					await this.redis.incrBy(`traffic:${userId}:total`, delta);
				} catch (_) {}
			}
		}
	}

	async stop() {
		if (this.flushTimer) {
			clearInterval(this.flushTimer);
			this.flushTimer = null;
		}
		await this.flushAll();
	}
}
