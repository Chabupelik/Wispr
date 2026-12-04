import { UserIdParamSchema } from "./common.schema.js";

export const AdminCommandSchema = {
	body: {
		type: "object",
		required: ["user_id", "command"],
		additionalProperties: true,
		properties: {
			user_id: { type: "string", minLength: 1 },
			command: { type: "string", minLength: 1 },
		},
	},
};

export const HwidNameSchema = {
	body: {
		type: "object",
		required: ["hwid", "name"],
		additionalProperties: true,
		properties: {
			hwid: { type: "string", minLength: 1 },
			name: { type: "string", minLength: 1 },
		},
	},
};

export const DeviceEventsQuerySchema = {
	querystring: {
		type: "object",
		additionalProperties: true,
		properties: {
			username: { type: "string" },
		},
	},
};

export const WispLogsQuerySchema = {
	querystring: {
		type: "object",
		additionalProperties: true,
		properties: {
			page: { type: "integer", minimum: 0, default: 0 },
			limit: { type: "integer", minimum: 1, maximum: 100, default: 10 },
			username: { type: "string" },
		},
	},
};

export const WispStatsQuerySchema = {
	querystring: {
		type: "object",
		additionalProperties: true,
		properties: {
			page: { type: "integer", minimum: 0, default: 0 },
			limit: { type: "integer", minimum: 1, maximum: 100, default: 10 },
			username: { type: "string" },
			start_date: { type: "string" },
			end_date: { type: "string" },
		},
	},
};

export const WhitelistUpsertSchema = {
	body: {
		type: "object",
		required: ["type", "value"],
		additionalProperties: true,
		properties: {
			type: { type: "string", enum: ["ip", "tg_id"] },
			value: { type: "string", minLength: 1 },
			name: { type: "string", nullable: true },
		},
	},
};

export const WhitelistDeleteSchema = {
	body: {
		type: "object",
		required: ["type", "value"],
		additionalProperties: true,
		properties: {
			type: { type: "string", enum: ["ip", "tg_id"] },
			value: { type: "string", minLength: 1 },
		},
	},
};

export const UpdateUserSchema = {
	params: UserIdParamSchema,
	body: {
		type: "object",
		required: ["username"],
		additionalProperties: true,
		properties: {
			username: { type: "string", minLength: 1 },
		},
	},
};

export const DeleteUserSchema = {
	params: UserIdParamSchema,
};
