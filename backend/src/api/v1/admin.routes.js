import {
	AdminCommandSchema,
	DeleteUserSchema,
	DeviceEventsQuerySchema,
	HwidNameSchema,
	UpdateUserSchema,
	WhitelistDeleteSchema,
	WhitelistUpsertSchema,
	WispLogsQuerySchema,
	WispStatsQuerySchema,
} from "../../schemas/admin.schema.js";

export default async function adminRoutes(fastify, { deps, container }) {
	fastify.post("/command", { schema: AdminCommandSchema, preValidation: deps.requireBot }, (req) => container.adminService.sendCommand(req.body));
	fastify.post("/hwid_name", { schema: HwidNameSchema, preValidation: deps.requireBot }, (req) => container.adminService.saveHwidName(req.body));
	fastify.get("/traffic", { preValidation: deps.requireBot }, () => container.adminService.getTraffic());
	fastify.get("/device_events", { schema: DeviceEventsQuerySchema, preValidation: deps.requireBot }, (req) => container.adminService.getDeviceEvents(req.query));
	fastify.delete("/device_events", { preValidation: deps.requireBot }, () => container.adminService.clearDeviceEvents());
	fastify.get("/wisp_logs", { schema: WispLogsQuerySchema, preValidation: deps.requireBot }, (req) => container.adminService.getWispLogs(req.query));
	fastify.delete("/wisp_logs", { preValidation: deps.requireBot }, () => container.adminService.clearWispLogs());
	fastify.get("/wisp_stats", { schema: WispStatsQuerySchema, preValidation: deps.requireBot }, (req) => container.adminService.getWispStats(req.query));
	fastify.get("/whitelists", { preValidation: deps.requireBot }, () => container.firewallService.getWhitelists());
	fastify.post("/whitelists", { schema: WhitelistUpsertSchema, preValidation: deps.requireBot }, (req) => container.firewallService.addWhitelist(req.body));
	fastify.delete("/whitelists", { schema: WhitelistDeleteSchema, preValidation: deps.requireBot }, (req) => container.firewallService.removeWhitelist(req.body));
	fastify.get("/users", { preValidation: deps.requireBot }, () => container.adminService.listUsers());
	fastify.put("/users/:id", { schema: UpdateUserSchema, preValidation: deps.requireBot }, (req) => container.adminService.updateUser(req.params.id, req.body));
	fastify.delete("/users/:id", { schema: DeleteUserSchema, preValidation: deps.requireBot }, (req) => container.adminService.deleteUser(req.params.id));
}
