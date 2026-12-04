import { createDependencies } from "../api/dependencies.js";
import { SecurityService } from "./security.js";
import { DeviceEventRepository } from "../repositories/DeviceEventRepository.js";
import { HwidRepository } from "../repositories/HwidRepository.js";
import { UserRepository } from "../repositories/UserRepository.js";
import { WhitelistRepository } from "../repositories/WhitelistRepository.js";
import { WispLogRepository } from "../repositories/WispLogRepository.js";
import { AdminService } from "../services/AdminService.js";
import { AuthService } from "../services/AuthService.js";
import { BrowserService } from "../services/BrowserService.js";
import { CleanupService } from "../services/CleanupService.js";
import { DeviceService } from "../services/DeviceService.js";
import { FirewallService } from "../services/FirewallService.js";
import { LogService } from "../services/LogService.js";
import { SseService } from "../services/SseService.js";
import { TrafficService } from "../services/TrafficService.js";
import { TunnelService } from "../services/TunnelService.js";
import { SocketRegistry } from "../websocket/SocketRegistry.js";
import { WispUpgradeHandler } from "../websocket/WispUpgradeHandler.js";

/**
 * Dependency injection container assembling repositories, services, and transport handlers.
 */
export function createContainer({ db, redis, settings }) {
	const security = new SecurityService(settings);

	const userRepo = new UserRepository(db);
	const whitelistRepo = new WhitelistRepository(db);
	const deviceEventRepo = new DeviceEventRepository(db);
	const wispLogRepo = new WispLogRepository(db);
	const hwidRepo = new HwidRepository(db);

	const socketRegistry = new SocketRegistry();
	const logService = new LogService(db);
	const firewallService = new FirewallService({ whitelistRepo });
	const trafficService = new TrafficService({ redis });
	const tunnelService = new TunnelService({ settings });
	const sseService = new SseService();
	const browserService = new BrowserService();
	const deviceService = new DeviceService({ deviceEventRepo });

	const authService = new AuthService({
		userRepo,
		deviceEventRepo,
		firewallService,
		socketRegistry,
		security,
		redis,
		settings,
	});

	const adminService = new AdminService({
		userRepo,
		deviceEventRepo,
		wispLogRepo,
		hwidRepo,
		trafficService,
		tunnelService,
		socketRegistry,
		sseService,
	});

	const cleanupService = new CleanupService({
		deviceEventRepo,
		wispLogRepo,
		settings,
	});

	const wispUpgradeHandler = new WispUpgradeHandler({
		firewallService,
		security,
		redis,
		userRepo,
		socketRegistry,
		trafficService,
		tunnelService,
		logService,
	});

	const deps = createDependencies({ security });

	const startBackgroundTasks = () => {
		trafficService.start();
		sseService.start();
		cleanupService.start();
	};

	const shutdown = async () => {
		socketRegistry.closeAll();
		wispUpgradeHandler.close();
		sseService.stop();
		cleanupService.stop();
		await trafficService.stop();
		await logService.shutdown();
	};

	return {
		db,
		redis,
		settings,
		security,
		deps,
		repos: {
			userRepo,
			whitelistRepo,
			deviceEventRepo,
			wispLogRepo,
			hwidRepo,
		},
		firewallService,
		trafficService,
		tunnelService,
		sseService,
		browserService,
		deviceService,
		authService,
		adminService,
		cleanupService,
		logService,
		socketRegistry,
		wispUpgradeHandler,
		startBackgroundTasks,
		shutdown,
	};
}
