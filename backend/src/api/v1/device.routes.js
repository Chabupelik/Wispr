import { DeviceEventCreateSchema } from "../../schemas/device.schema.js";

export default async function deviceRoutes(fastify, { deps, container }) {
	fastify.post("/event", { schema: DeviceEventCreateSchema, preValidation: deps.optionalAuth }, (req) => container.deviceService.logEvent(req.body, req.user));
}
