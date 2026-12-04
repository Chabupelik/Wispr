import { BrowserDownloadSchema } from "../../schemas/tunnel.schema.js";

export default async function browserRoutes(fastify, { container }) {
	fastify.get("/download/:filename", { schema: BrowserDownloadSchema }, (req, reply) => container.browserService.streamDownload(req.params.filename, reply));
}
