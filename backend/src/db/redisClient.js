import { createClient } from "redis";

/**
 * Creates and connects a Redis client instance.
 */
export function createRedisClient(redisUrl) {
	const client = createClient({ url: redisUrl });
	client.on("error", (err) => console.error("[REDIS ERROR]", err));
	return client;
}

export async function connectRedis(redisClient) {
	try {
		await redisClient.connect();
	} catch (err) {
		console.error("[REDIS CONNECT ERROR]", err);
	}
}
