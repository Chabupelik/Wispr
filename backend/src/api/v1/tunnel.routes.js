export default async function tunnelRoutes(fastify, { deps, container }) {
	fastify.post("/tunnel/assign", { preValidation: deps.requireAuth }, (req) => container.tunnelService.assignDomain(req.user.id));
	fastify.get("/events", { preValidation: deps.requireAuth }, (req, reply) => container.sseService.subscribe(req.user.id, req, reply));
}
