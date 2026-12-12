import { createServer } from "node:http";
import Fastify from "fastify";
import { registerCorsPlugin } from "./api/plugins/cors.plugin.js";
import { registerEncryptionPlugin } from "./api/plugins/encryption.plugin.js";
import {
	isProbeAuthorized,
	isProbePath,
	registerHealthRoutes,
} from "./api/health.routes.js";
import { registerApiV1 } from "./api/v1/index.js";
import { getSettings } from "./core/config.js";
import { createContainer } from "./core/container.js";
import { AppError } from "./core/errors.js";
import { createDbPool, waitForDatabase } from "./db/database.js";
import { runMigrations } from "./db/migrator.js";
import { connectRedis, createRedisClient } from "./db/redisClient.js";

function extractClientIp(req) {
	let clientIp = req.headers["x-forwarded-for"] || req.socket.remoteAddress;
	if (clientIp && typeof clientIp === "string") {
		clientIp = clientIp.split(",")[0].trim();
	}
	return clientIp;
}

function createHttpServerFactory({ container }) {
	return (handler) => {
		return createServer()
			.on("connection", (sock) => {
				sock.setNoDelay(true);
				sock.setKeepAlive(true, 15000);
			})
			.on("request", (req, res) => {
				const url = req.url || "";
				if (isProbePath(url)) {
					if (!isProbeAuthorized(req, container.security)) {
						try {
							req.socket.destroy();
						} catch (_) {}
						return;
					}
					handler(req, res);
					return;
				}

				const isApiOrStatic =
					url.startsWith("/api/") ||
					url.startsWith("/v1/bundle/") ||
					url.startsWith("/v1/transport/") ||
					url.startsWith("/v1/mux/") ||
					url.startsWith("/v1/live/");

				if (!isApiOrStatic) {
					res.setHeader("Cross-Origin-Opener-Policy", "same-origin");
					res.setHeader("Cross-Origin-Embedder-Policy", "require-corp");
				}

				const clientIp = extractClientIp(req);
				const botToken = req.headers["x-bot-token"];
				const isBot = container.security.isValidBotToken(botToken);

				if (!isBot && !container.firewallService.isIpAllowed(clientIp)) {
					console.warn(`[FIREWALL HTTP] Blocked request from IP: ${clientIp}`);
					res.statusCode = 403;
					res.setHeader("Content-Type", "application/json");
					res.setHeader("Access-Control-Allow-Origin", req.headers.origin || "*");
					res.setHeader("Access-Control-Allow-Credentials", "true");
					res.setHeader("Access-Control-Allow-Headers", "*");
					res.setHeader("Access-Control-Allow-Methods", "*");
					res.end(JSON.stringify({ error: `Access denied by IP whitelist: ${clientIp}` }));
					return;
				}

				handler(req, res);
			})
			.on("upgrade", (req, socket, head) => {
				container.wispUpgradeHandler.handleUpgrade(req, socket, head);
			});
	};
}

/**
 * Builds and configures the Fastify application instance.
 */
export function createApp({
	container,
	logger = true,
	useCustomServerFactory = true,
	isShuttingDown = () => false,
} = {}) {
	const fastifyOptions = { logger };
	if (useCustomServerFactory) {
		fastifyOptions.serverFactory = createHttpServerFactory({ container });
	}

	const app = Fastify(fastifyOptions);

	app.addHook("onRequest", async (req) => {
		if (logger && !isProbePath(req.url)) {
			console.log(`[HTTP REQ] ${req.method} ${req.url}`);
		}
	});

	registerEncryptionPlugin(app, { security: container.security, redis: container.redis });
	registerCorsPlugin(app);

	app.setErrorHandler((err, _req, reply) => {
		if (err instanceof AppError) {
			return reply.code(err.statusCode).send({
				status: "error",
				error: err.message,
				message: err.message,
			});
		}

		if (err.validation) {
			const detail = err.validation[0]?.message || err.message || "Validation error";
			return reply.code(400).send({
				status: "error",
				error: detail,
				message: detail,
			});
		}

		console.error("[HTTP ERROR]", err);
		const msg = err.message || "Internal server error";
		return reply.code(err.statusCode || 500).send({
			status: "error",
			error: msg,
			message: msg,
		});
	});

	app.setNotFoundHandler((req) => {
		try {
			req.raw.destroy();
		} catch (_) {}
	});

	registerHealthRoutes(app, {
		container,
		isShuttingDown,
	});

	app.register(registerApiV1, {
		deps: container.deps,
		container,
	});

	app.server?.on("listening", () => {
		const address = app.server.address();
		if (address && typeof address === "object") {
			console.log(`[BACKEND] Listening on http://0.0.0.0:${address.port}`);
		}
	});

	return app;
}

/**
 * Bootstraps DB, runs pending migrations, warms Redis/firewall caches, and starts HTTP/WISP server.
 */
export async function startServer() {
	process.on("uncaughtException", (err) => {
		console.error("[BACKEND CRITICAL] Uncaught exception:", err);
	});
	process.on("unhandledRejection", (reason) => {
		console.error("[BACKEND CRITICAL] Unhandled rejection:", reason);
	});

	const settings = getSettings();
	const db = createDbPool(settings.databaseUrl);
	await waitForDatabase(db);

	const migrationRes = await runMigrations(db);
	if (migrationRes.applied.length > 0) {
		console.log(`[MIGRATOR] Applied migrations: ${migrationRes.applied.join(", ")}`);
	} else {
		console.log(`[MIGRATOR] Schema up to date (${migrationRes.skipped.length} applied)`);
	}

	const redis = createRedisClient(settings.redisUrl);
	await connectRedis(redis);

	const container = createContainer({ db, redis, settings });
	await container.firewallService.load();
	container.startBackgroundTasks();

	let shuttingDown = false;
	const app = createApp({
		container,
		logger: true,
		useCustomServerFactory: true,
		isShuttingDown: () => shuttingDown,
	});

	const shutdown = async () => {
		shuttingDown = true;
		console.log("[BACKEND] Получен сигнал завершения. Закрываем соединения...");
		await container.shutdown();
		await app.close().catch(() => {});
		await db.end().catch(() => {});
		await redis.quit().catch(() => {});
		process.exit(0);
	};

	process.on("SIGINT", shutdown);
	process.on("SIGTERM", shutdown);

	await app.listen({ port: settings.port, host: settings.host });
	return { app, container };
}
