/**
 * Application configuration loaded from environment variables.
 */
export function loadSettings(env = process.env) {
	const rootDomain = env.ROOT_DOMAIN || "";
	const port = Number.parseInt(env.PORT || "", 10);

	return Object.freeze({
		port: Number.isFinite(port) && port > 0 ? port : 8080,
		host: env.HOST || "0.0.0.0",
		rootDomain,
		databaseUrl: env.DATABASE_URL || "",
		redisUrl: env.REDIS_URL || "",
		jwtSecret: env.JWT_SECRET || "",
		wispSalt: env.WISP_SALT || "",
		botApiSecret: env.API_SECRET || env.BOT_TOKEN || "",
		wispDomains: Object.freeze([
			{ domain: `stream.${rootDomain}`, weight: 1 },
			{ domain: `cdn.${rootDomain}`, weight: 1 },
			{ domain: `media.${rootDomain}`, weight: 1 },
			{ domain: `edge.${rootDomain}`, weight: 1 },
			{ domain: `assets.${rootDomain}`, weight: 1 },
		]),
		otpTtlSeconds: 120,
		accessTokenTtl: "15m",
		refreshTokenTtl: "30d",
		sessionOtpVerifyTtlSeconds: 7 * 24 * 60 * 60,
		sessionRefreshTtlSeconds: 30 * 24 * 60 * 60,
		deviceEventsRetentionDays: 30,
		wispLogsRetentionDays: 3,
	});
}

let cachedSettings = null;

/**
 * Returns memoized global Settings instance.
 * @returns {ReturnType<typeof loadSettings>}
 */
export function getSettings() {
	if (!cachedSettings) {
		cachedSettings = loadSettings();
	}
	return cachedSettings;
}
