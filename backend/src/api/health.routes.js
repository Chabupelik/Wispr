import { ForbiddenError } from "../core/errors.js";

const PROBE_PATHS = new Set(["/health", "/ready"]);
const PROBE_TIMEOUT_MS = 1500;

export function isProbePath(rawUrl) {
	const pathname = String(rawUrl || "").split("?")[0];
	return PROBE_PATHS.has(pathname);
}

function isPrivateIpv4(ip) {
	const parts = ip.split(".");
	if (parts.length !== 4) return false;
	const nums = parts.map((p) => Number(p));
	if (nums.some((n) => !Number.isInteger(n) || n < 0 || n > 255)) return false;
	const [a, b] = nums;
	if (a === 127 || a === 10) return true;
	if (a === 172 && b >= 16 && b <= 31) return true;
	if (a === 192 && b === 168) return true;
	return false;
}

export function isLocalNetworkAddress(rawIp) {
	if (!rawIp || typeof rawIp !== "string") return false;
	const normalized = rawIp.trim().toLowerCase().split("%")[0].replace(/^::ffff:/, "");
	if (normalized === "::1") return true;
	if (isPrivateIpv4(normalized)) return true;
	// IPv6 ULA (fc00::/7) or link-local (fe80::/10)
	const firstHextet = Number.parseInt(normalized.split(":")[0] || "", 16);
	if (!Number.isNaN(firstHextet) && normalized.includes(":")) {
		if ((firstHextet & 0xfe00) === 0xfc00) return true;
		if ((firstHextet & 0xffc0) === 0xfe80) return true;
	}
	return false;
}

export function isProbeAuthorized(req, security) {
	const botToken = req?.headers?.["x-bot-token"];
	if (security?.isValidBotToken(botToken)) {
		return true;
	}
	if (
		req?.headers?.["x-forwarded-for"] ||
		req?.headers?.["x-real-ip"] ||
		req?.headers?.forwarded
	) {
		return false;
	}
	const socketIp = req?.raw?.socket?.remoteAddress || req?.socket?.remoteAddress || req?.ip;
	return isLocalNetworkAddress(socketIp);
}

function withTimeout(promise, timeoutMs, label) {
	let timer;
	const timeoutPromise = new Promise((_, reject) => {
		timer = setTimeout(() => {
			reject(new Error(`${label} probe timeout (${timeoutMs}ms)`));
		}, timeoutMs);
		if (timer.unref) timer.unref();
	});

	return Promise.race([Promise.resolve(promise), timeoutPromise]).finally(() => {
		if (timer) clearTimeout(timer);
	});
}

async function checkDatabase(db) {
	if (!db || typeof db.query !== "function") {
		throw new Error("Database client unavailable");
	}
	await withTimeout(db.query("SELECT 1"), PROBE_TIMEOUT_MS, "db");
}

async function checkRedis(redis) {
	if (!redis || redis.isReady === false) {
		throw new Error("Redis client not ready");
	}
	const op = typeof redis.ping === "function" ? redis.ping() : redis.get("__ready_probe__");
	await withTimeout(op, PROBE_TIMEOUT_MS, "redis");
}

/**
 * Registers loopback/internal-only liveness (/health) and readiness (/ready) probe routes.
 */
export function registerHealthRoutes(fastify, { container, isShuttingDown = () => false }) {
	const requireProbeAccess = async (req) => {
		if (!isProbeAuthorized(req, container.security)) {
			throw new ForbiddenError("Доступ запрещён");
		}
	};

	const handleLiveness = async (_req, reply) => {
		if (isShuttingDown()) {
			return reply.code(503).send({
				status: "shutting_down",
				uptimeSeconds: Math.floor(process.uptime()),
			});
		}
		return reply.code(200).send({
			status: "ok",
			uptimeSeconds: Math.floor(process.uptime()),
		});
	};

	const handleReadiness = async (_req, reply) => {
		if (isShuttingDown()) {
			return reply.code(503).send({
				status: "error",
				checks: { db: "shutting_down", redis: "shutting_down" },
			});
		}

		const [dbResult, redisResult] = await Promise.allSettled([
			checkDatabase(container.db),
			checkRedis(container.redis),
		]);

		const dbOk = dbResult.status === "fulfilled";
		const redisOk = redisResult.status === "fulfilled";

		if (!dbOk) {
			console.error("[READY] DB check failed:", dbResult.reason?.message || dbResult.reason);
		}
		if (!redisOk) {
			console.error("[READY] Redis check failed:", redisResult.reason?.message || redisResult.reason);
		}

		const statusCode = dbOk && redisOk ? 200 : 503;
		return reply.code(statusCode).send({
			status: dbOk && redisOk ? "ok" : "error",
			checks: {
				db: dbOk ? "ok" : "error",
				redis: redisOk ? "ok" : "error",
			},
		});
	};

	fastify.get("/health", { preValidation: requireProbeAccess }, handleLiveness);
	fastify.get("/ready", { preValidation: requireProbeAccess }, handleReadiness);
}
