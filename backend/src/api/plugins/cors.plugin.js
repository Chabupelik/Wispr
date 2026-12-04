import fastifyCors from "@fastify/cors";

/**
 * Configures CORS policy across all API routes.
 */
export function registerCorsPlugin(fastify) {
	fastify.register(fastifyCors, {
		origin: true,
		methods: ["GET", "POST", "PUT", "DELETE", "OPTIONS"],
		allowedHeaders: [
			"Content-Type",
			"Authorization",
			"x-bot-token",
			"x-encrypted-payload",
			"x-session-uid",
		],
		exposedHeaders: ["x-encrypted-payload"],
		credentials: true,
	});
}
