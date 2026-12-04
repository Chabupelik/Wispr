import { BadRequestError } from "../../core/errors.js";

/**
 * Registers content-type parsers and transparent AES-GCM payload encryption hooks.
 */
export function registerEncryptionPlugin(fastify, security) {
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
			try {
				req.body = security.decryptPayloadBuffer(req.body);
				req.raw.encryptedResponseRequested = true;
			} catch (err) {
				console.error("[API DECRYPT ERROR]", err);
				throw new BadRequestError("Failed to decrypt payload");
			}
		}
	});

	fastify.addHook("onSend", async (req, reply, payload) => {
		if (req.raw.encryptedResponseRequested && payload) {
			try {
				const encryptedPayload = security.encryptPayload(payload);
				reply.header("x-encrypted-payload", "1");
				reply.header("content-type", "application/octet-stream");
				return encryptedPayload;
			} catch (err) {
				console.error("[API ENCRYPT ERROR]", err);
			}
		}
		return payload;
	});
}
