import {
	ExchangeConfirmSchema,
	ExchangeStartSchema,
	OtpGenerateSchema,
	RefreshSchema,
	RegisterSchema,
} from "../../schemas/auth.schema.js";

export default async function authRoutes(fastify, { deps, container }) {
	fastify.post("/register", { schema: RegisterSchema, preValidation: deps.requireBot }, (req) => container.authService.register(req.body));
	fastify.post("/otp/generate", { schema: OtpGenerateSchema, preValidation: deps.requireBot }, (req) => container.authService.generateOtp(req.body));
	fastify.post("/exchange", { schema: ExchangeStartSchema }, (req) => container.authService.exchangeStart(req.body));
	fastify.post("/exchange/confirm", { schema: ExchangeConfirmSchema }, (req) => container.authService.exchangeConfirm(req.body));
	fastify.post("/refresh", { schema: RefreshSchema }, (req) => container.authService.refresh(req.body, req.headers.cookie));
	fastify.post("/logout", { preValidation: deps.requireAuth }, (req) => container.authService.logout(req.user));
}
