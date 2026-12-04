export const StatusOkSchema = {
	type: "object",
	properties: {
		status: { type: "string", const: "ok" },
	},
};

export const UserIdParamSchema = {
	type: "object",
	required: ["id"],
	properties: {
		id: { type: "string", minLength: 1 },
	},
};
