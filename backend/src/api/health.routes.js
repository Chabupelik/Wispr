import { ForbiddenError } from "../core/errors.js";

const PROBE_PATHS = new Set(["/health", "/ready"]);
const PROBE_TIMEOUT_MS = 1500;

export function isProbePath(rawUrl) {
	const pathname = String(rawUrl || "").split("?")[0];
	return PROBE_PATHS.has(pathname);
}

export function isLoopbackAddress(rawIp) {
	if (!rawIp || typeof rawIp !== "string") return false;
	const normalized = rawIp.trim().toLowerCase().replace(/^::ffff:/, "");
	return normalized === "::1" || normalized === "127.0.0.1" || normalized.startsWith("127.");
}

export function isProbeAuthorized(req, security) {
	const botToken = req?.headers?.["x-bot-token"];
	if (security?.isValidBotToken(botToken)) {
		return true;
	}
	if (req?.headers?.["x-forwarded-for"]) {
		return false;
	}
	const socketIp = req?.raw?.socket?.remoteAddress || req?.socket?.remoteAddress || req?.ip;
	return isLoopbackAddress(socketIp);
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
