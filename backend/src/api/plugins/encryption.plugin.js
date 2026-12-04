import { BadRequestError, UnauthorizedError } from "../../core/errors.js";

function extractSessionUid(req, security) {
	const authHeader = req.headers["authorization"];
	let jwtUid = null;
	if (authHeader && typeof authHeader === "string" && authHeader.startsWith("Bearer ")) {
		const token = authHeader.slice(7).trim();
		if (token) {
			try {
				const isRefresh = (req.url || "").includes("/api/auth/refresh");
				const decoded = security.verifyJwt(token, isRefresh ? { ignoreExpiration: true } : undefined);
				jwtUid = decoded?.id ? String(decoded.id) : null;
			} catch {
				jwtUid = null;
			}
		}
	}

	const rawHeaderUid = req.headers["x-session-uid"];
	const headerUid = typeof rawHeaderUid === "string" && rawHeaderUid.trim() ? rawHeaderUid.trim() : null;

	if (jwtUid && headerUid && jwtUid !== headerUid) {
		throw new BadRequestError("Session identity mismatch");
	}
	return jwtUid || headerUid;
}

/**
 * Registers content-type parsers and per-session AES-256-GCM payload encryption hooks.
 */
export function registerEncryptionPlugin(fastify, { security, redis }) {
	fastify.addContentTypeParser(
		"application/octet-stream",
		{ parseAs: "buffer" },
		(req, body, done) => done(null, body),
	);

	fastify.addContentTypeParser(
		"text/plain",
		{ parseAs: "string" },
		(req, body, done) => {
			try {
				done(null, JSON.parse(body));
			} catch (err) {
				done(err, undefined);
			}
		},
	);

	// Run decryption in preValidation so AJV schemas validate the decrypted body.
	fastify.addHook("preValidation", async (req) => {
		if (req.headers["x-encrypted-payload"] === "1" && req.body) {
			const uid = extractSessionUid(req, security);
			if (!uid) {
				throw new UnauthorizedError("Missing session identity for encrypted payload");
			}

			const sessionRaw = await redis.get(`session:${uid}`);
			let sessionData = null;
			if (sessionRaw) {
				try {
					sessionData = JSON.parse(sessionRaw);
				} catch {
					sessionData = null;
				}
			}
			if (!sessionData?.apiKey) {
				throw new UnauthorizedError("Encryption session not found");
			}

			const apiKeyBuf = Buffer.from(sessionData.apiKey, "base64");
			try {
				req.body = security.decryptPayloadBufferWithKey(apiKeyBuf, req.body);
				req.raw.encryptedResponseRequested = true;
				req.raw.sessionApiKey = apiKeyBuf;
			} catch (err) {
				apiKeyBuf.fill(0);
				console.error("[API DECRYPT ERROR]", err);
				throw new BadRequestError("Failed to decrypt payload");
			}
		}
	});

	fastify.addHook("onSend", async (req, reply, payload) => {
		const apiKeyBuf = req.raw.sessionApiKey;
		if (req.raw.encryptedResponseRequested && payload && Buffer.isBuffer(apiKeyBuf)) {
			try {
				const encryptedPayload = security.encryptPayloadWithKey(apiKeyBuf, payload);
				reply.header("x-encrypted-payload", "1");
				reply.header("content-type", "application/octet-stream");
				return encryptedPayload;
			} catch (err) {
				console.error("[API ENCRYPT ERROR]", err);
			} finally {
				apiKeyBuf.fill(0);
			}
		} else if (Buffer.isBuffer(apiKeyBuf)) {
			apiKeyBuf.fill(0);
		}
		return payload;
	});
}
