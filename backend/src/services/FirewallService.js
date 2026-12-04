import ipRangeCheck from "ip-range-check";

const IP_CACHE_MAX_SIZE = 2000;

/**
 * Manages IP/CIDR and Telegram ID whitelists with cached fast lookup.
 */
export class FirewallService {
	constructor({ whitelistRepo }) {
		this.whitelistRepo = whitelistRepo;
		this.allowedIps = [];
		this.allowedTgIds = new Map();
		this.allowedIpExactSet = new Set();
		this.allowedIpRanges = [];
		this.ipCheckCache = new Map();
	}

	_rebuildIpStructures() {
		this.ipCheckCache.clear();
		this.allowedIpExactSet = new Set();
		this.allowedIpRanges = [];
		for (const val of this.allowedIps) {
			if (val.includes("/")) {
				this.allowedIpRanges.push(val);
			} else {
				this.allowedIpExactSet.add(val);
			}
		}
	}

	async load() {
		try {
			const rows = await this.whitelistRepo.findAll();
			const ips = [];
			const tgs = new Map();
			for (const row of rows) {
				if (row.type === "ip") ips.push(row.value);
				if (row.type === "tg_id") tgs.set(row.value, row.name || null);
			}
			this.allowedIps = ips;
			this.allowedTgIds = tgs;
			this._rebuildIpStructures();
			console.log(`[FIREWALL] Loaded ${ips.length} IPs and ${tgs.size} TG IDs.`);
		} catch (e) {
			console.error("[FIREWALL] Error loading whitelists:", e);
		}
	}

	isIpAllowed(clientIp) {
		if (!clientIp) return false;
		if (this.allowedIpExactSet.has("all")) return true;
		if (this.allowedIps.length === 0) return false;
		if (this.allowedIpExactSet.has(clientIp)) return true;
		if (this.allowedIpRanges.length === 0) return false;

		if (this.ipCheckCache.has(clientIp)) {
			return this.ipCheckCache.get(clientIp);
		}

		const isMatch = ipRangeCheck(clientIp, this.allowedIpRanges);
		if (this.ipCheckCache.size >= IP_CACHE_MAX_SIZE) {
			const firstKey = this.ipCheckCache.keys().next().value;
			this.ipCheckCache.delete(firstKey);
		}
		this.ipCheckCache.set(clientIp, isMatch);
		return isMatch;
	}

	getAllowedTgName(tgId) {
		if (!tgId) return null;
		const key = String(tgId);
		return this.allowedTgIds.has(key) ? this.allowedTgIds.get(key) : null;
	}

	getWhitelists() {
		const tgIds = Array.from(this.allowedTgIds.entries()).map(([id, name]) => ({ id, name }));
		return { status: "ok", ips: this.allowedIps, tg_ids: tgIds };
	}

	async addWhitelist({ type, value, name = null }) {
		await this.whitelistRepo.upsert({ type, value, name });
		if (type === "ip") {
			if (!this.allowedIps.includes(value)) {
				this.allowedIps.push(value);
			}
			this._rebuildIpStructures();
		} else if (type === "tg_id") {
			this.allowedTgIds.set(value, name || null);
		}
		return { status: "ok" };
	}

	async removeWhitelist({ type, value }) {
		await this.whitelistRepo.deleteByTypeAndValue({ type, value });
		if (type === "ip") {
			this.allowedIps = this.allowedIps.filter((v) => v !== value);
			this._rebuildIpStructures();
		} else if (type === "tg_id") {
			this.allowedTgIds.delete(value);
		}
		return { status: "ok" };
	}
}
