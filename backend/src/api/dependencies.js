import { ForbiddenError, UnauthorizedError } from "../core/errors.js";

/**
 * Dependency factories matching Fastify preValidation/preHandler lifecycle hooks.
 */
export function createDependencies({ security }) {
	const extractBearerToken = (req) => {
		const authHeader = req.headers["authorization"];
		if (!authHeader || !authHeader.startsWith("Bearer ")) return null;
		return authHeader.slice(7).trim() || null;
	};

	const requireAuth = async (req) => {
		const token = extractBearerToken(req);
		if (!token) {
			throw new UnauthorizedError("Токен отсутствует");
		}
		try {
			req.user = security.verifyJwt(token);
		} catch {
			throw new ForbiddenError("Невалидный токен");
		}
	};

	const optionalAuth = async (req) => {
		req.user = null;
		const token = extractBearerToken(req);
		if (!token) return;
		try {
			req.user = security.verifyJwt(token);
		} catch {
			req.user = null;
		}
	};

	const requireBot = async (req) => {
		const botToken = req.headers["x-bot-token"];
		if (!security.isValidBotToken(botToken)) {
			throw new ForbiddenError("Доступ запрещен");
		}
	};

	return {
		requireAuth,
		optionalAuth,
		requireBot,
	};
}
