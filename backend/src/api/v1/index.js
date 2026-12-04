import adminRoutes from "./admin.routes.js";
import authRoutes from "./auth.routes.js";
import browserRoutes from "./browser.routes.js";
import deviceRoutes from "./device.routes.js";
import tunnelRoutes from "./tunnel.routes.js";

export async function registerApiV1(fastify, { deps, container }) {
	fastify.register(authRoutes, { prefix: "/api/auth", deps, container });
	fastify.register(adminRoutes, { prefix: "/api/admin", deps, container });
	fastify.register(deviceRoutes, { prefix: "/api/device", deps, container });
	fastify.register(browserRoutes, { prefix: "/api/browser", container });
	fastify.register(tunnelRoutes, { prefix: "/api", deps, container });
}
