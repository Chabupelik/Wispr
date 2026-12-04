// frontend/src/stores/auth.store.js
import { defineStore } from 'pinia';
import { ref } from 'vue';
import axios from 'axios';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { WebviewWindow } from '@tauri-apps/api/webviewWindow';
import { useBrowserStore } from './browser.store';
import { fetchEventSource } from '@microsoft/fetch-event-source';

const API_BASE = import.meta.env.VITE_API_BASE;

if (!API_BASE) {
    throw new Error("Missing VITE_API_BASE in frontend .env");
}

const DOMAINS = ['stream', 'cdn', 'media', 'edge', 'assets'];
const getDynamicApiBase = () => {
    const randomSub = DOMAINS[Math.floor(Math.random() * DOMAINS.length)];
    const url = new URL(API_BASE);
    url.hostname = `${randomSub}.${url.hostname}`;
    return url.toString().replace(/\/$/, '');
};

export const useAuthStore = defineStore('auth', () => {
    const user = ref(null);
    const accessToken = ref('');
    const refreshToken = ref('');
    const deviceId = ref('');
    const proxyInfo = ref(null);
    const isProxyReady = ref(false);
    
    // 'idle' | 'authenticating' | 'connecting' | 'morphing' | 'done'
    const transitionPhase = ref('idle');
    const isDeviceFoundToastVisible = ref(false);
    const decoyInstanceKey = ref(0);
    let sseAbortController = null;
    let sseRetryCount = 0;
    let sseRetryTimer = null;
    let tokenRefreshTimer = null;
    let unlistenTunnelAuth = null;
    let morphTimer = null;
    let authGeneration = 0;

    const clearMorphTimer = () => {
        if (morphTimer) {
            clearTimeout(morphTimer);
            morphTimer = null;
        }
    };
    const SSE_MAX_RETRY_DELAY_MS = 30000;
    const TOKEN_REFRESH_INTERVAL_MS = 10 * 60 * 1000;

    const initSse = () => {
        if (sseAbortController) {
            sseAbortController.abort();
        }
        if (sseRetryTimer) {
            clearTimeout(sseRetryTimer);
            sseRetryTimer = null;
        }
        sseAbortController = new AbortController();

        fetchEventSource(`${getDynamicApiBase()}/api/events`, {
            headers: {
                'Authorization': `Bearer ${accessToken.value}`
            },
            signal: sseAbortController.signal,
            onopen(response) {
                if (response.ok) {
                    // Успешное подключение — сбрасываем счётчик попыток
                    sseRetryCount = 0;
                    return;
                }
                if (response.status === 401 || response.status === 403) {
                    // Токен протух — пробуем обновить и переподключиться
                    throw new Error(`SSE_AUTH_ERROR:${response.status}`);
                }
                // Остальные ошибки (5xx, сеть) — бросаем, чтобы сработал onerror
                throw new Error(`SSE_HTTP_ERROR:${response.status}`);
            },
            onmessage(msg) {
                if (msg.data) {
                    try {
                        const data = JSON.parse(msg.data);
                        if (data.cmd === 'find') {
                            WebviewWindow.getByLabel('find-widget').then(widget => {
                                if (widget) {
                                    widget.show();
                                    setTimeout(() => {
                                        widget.hide();
                                    }, 10000);
                                }
                            });
                        } else if (data.cmd === 'norm') {
                            logout();
                        } else if (data.cmd === 'del') {
                            invoke('self_destruct');
                        }
                    } catch (e) {
                        console.error('SSE parsing error:', e);
                    }
                }
            },
            onclose() {
                // Сервер закрыл соединение — переподключаемся через backoff
                if (!sseAbortController?.signal.aborted) {
                    scheduleSSEReconnect();
                }
            },
            onerror(err) {
                const isAuthError = err?.message?.startsWith('SSE_AUTH_ERROR');
                if (isAuthError) {
                    // Пробуем обновить токен, затем переподключаемся
                    scheduleSSEReconnect(true);
                } else {
                    // Сетевая ошибка — exponential backoff
                    scheduleSSEReconnect();
                }
                // Бросаем дальше, чтобы fetch-event-source не делал свой retry
                throw err;
            }
        });
    };

    const refreshSessionToken = async () => {
        if (!refreshToken.value && !accessToken.value) return null;
        try {
            const { default: api } = await import('../services/api.js');
            const { data } = await api.post('/api/auth/refresh', {
                refresh_token: refreshToken.value,
                device_id: deviceId.value
            });
            if (data.accessToken) {
                accessToken.value = data.accessToken;
                if (data.refreshToken) {
                    refreshToken.value = data.refreshToken;
                }
                axios.defaults.headers.common['Authorization'] = `Bearer ${data.accessToken}`;
                api.defaults.headers.common['Authorization'] = `Bearer ${data.accessToken}`;
                await invoke('update_tunnel_token', { token: data.accessToken }).catch(() => {});
                return data.accessToken;
            }
        } catch (e) {
            console.error('[AUTH] Session token refresh failed:', e);
            throw e;
        }
        return null;
    };

    const startTokenRefreshLoop = () => {
        if (tokenRefreshTimer) {
            clearInterval(tokenRefreshTimer);
        }
        tokenRefreshTimer = setInterval(() => {
            if (!accessToken.value || !refreshToken.value) return;
            refreshSessionToken().catch(() => {});
        }, TOKEN_REFRESH_INTERVAL_MS);
    };

    const stopTokenRefreshLoop = () => {
        if (tokenRefreshTimer) {
            clearInterval(tokenRefreshTimer);
            tokenRefreshTimer = null;
        }
    };

    const scheduleSSEReconnect = (needsTokenRefresh = false) => {
        if (sseAbortController?.signal.aborted) return; // Выход намеренный — не реконнектим
        if (!accessToken.value) return; // Не залогинен

        const delay = Math.min(1000 * Math.pow(2, sseRetryCount), SSE_MAX_RETRY_DELAY_MS);
        sseRetryCount++;
        console.warn(`[SSE] Reconnect in ${delay}ms (attempt ${sseRetryCount}, needsRefresh=${needsTokenRefresh})`);

        sseRetryTimer = setTimeout(async () => {
            if (!accessToken.value) return;
            if (needsTokenRefresh) {
                try {
                    await refreshSessionToken();
                } catch (e) {
                    console.error('[SSE] Token refresh failed, giving up:', e);
                    return;
                }
            }
            initSse();
        }, delay);
    };

    const closeSse = () => {
        if (sseRetryTimer) {
            clearTimeout(sseRetryTimer);
            sseRetryTimer = null;
        }
        if (sseAbortController) {
            sseAbortController.abort();
            sseAbortController = null;
        }
        sseRetryCount = 0;
    };

    // Инициализация Device ID из Rust ядра
    const initDeviceId = async () => {
        try {
            deviceId.value = await invoke('get_device_id');
        } catch (e) {
            console.warn('Не удалось получить Device ID из Rust, используем fallback:', e);
            deviceId.value = 'desktop-fallback';
        }
    };



    // Вход через zero-knowledge SPAKE2 обмен по коду из Telegram (id-секрет)
    const loginWithOtp = async (code) => {
        const currentGen = ++authGeneration;
        let authCode = code;
        try {
            clearMorphTimer();
            transitionPhase.value = 'authenticating';
            await initDeviceId();
            if (currentGen !== authGeneration) return false;

            const { identity, point } = await invoke('spake2_begin', { code: authCode });
            authCode = '';
            if (currentGen !== authGeneration) {
                await invoke('crypto_clear_session').catch(() => {});
                return false;
            }

            const exchangeRes = await axios.post(`${getDynamicApiBase()}/api/auth/exchange`, {
                identity,
                point,
                device_id: deviceId.value,
            });
            const exchangeData = exchangeRes.data;
            if (currentGen !== authGeneration || exchangeData?.status !== 'ok') {
                await invoke('crypto_clear_session').catch(() => {});
                return false;
            }

            const { proof } = await invoke('spake2_complete', {
                pointB: exchangeData.point,
                exchangeId: exchangeData.exchange_id,
                deviceId: deviceId.value,
            });
            if (currentGen !== authGeneration) {
                await invoke('crypto_clear_session').catch(() => {});
                return false;
            }

            const confirmRes = await axios.post(`${getDynamicApiBase()}/api/auth/exchange/confirm`, {
                exchange_id: exchangeData.exchange_id,
                proof,
                device_id: deviceId.value,
            });
            const confirmData = confirmRes.data;
            if (currentGen !== authGeneration || confirmData?.status !== 'ok' || !confirmData?.encrypted_session) {
                await invoke('crypto_clear_session').catch(() => {});
                return false;
            }

            const data = await invoke('spake2_activate_session', {
                encryptedSession: confirmData.encrypted_session,
            });

            if (currentGen !== authGeneration) {
                await invoke('crypto_clear_session').catch(() => {});
                return false;
            }

            const token = data.accessToken;
            user.value = data.user;
            accessToken.value = token;
            refreshToken.value = data.refreshToken || '';
            axios.defaults.headers.common['Authorization'] = `Bearer ${token}`;
            const { default: api } = await import('../services/api.js');
            api.defaults.headers.common['Authorization'] = `Bearer ${token}`;

            transitionPhase.value = 'connecting';

            // Request domain assignment from backend
            let assignedDomain;
            try {
                const assignResp = await axios.post(`${getDynamicApiBase()}/api/tunnel/assign`, {}, {
                    headers: { Authorization: `Bearer ${token}` },
                });
                assignedDomain = assignResp.data.domain;
            } catch (e) {
                console.error('Ошибка получения поддомена:', e);
                // Fallback to stream domain instead of main domain
                const url = new URL(API_BASE);
                assignedDomain = `stream.${url.hostname}`;
            }

            if (currentGen !== authGeneration) return false;

            const wispUrl = `wss://${assignedDomain}/v1/live/`;
            await startProxyTunnel(token, wispUrl);

            if (currentGen !== authGeneration) {
                await invoke('stop_tunnel').catch(() => {});
                await invoke('crypto_clear_session').catch(() => {});
                return false;
            }

            if (unlistenTunnelAuth) {
                unlistenTunnelAuth();
                unlistenTunnelAuth = null;
            }
            unlistenTunnelAuth = await listen('tunnel-auth-error', (event) => {
                console.warn('[TUNNEL] Auth rejected by server:', event.payload);
                logout();
            }).catch(() => null);

            if (currentGen !== authGeneration) return false;

            startTokenRefreshLoop();

            transitionPhase.value = 'morphing';
            morphTimer = setTimeout(() => {
                morphTimer = null;
                if (currentGen === authGeneration && isProxyReady.value && accessToken.value) {
                    transitionPhase.value = 'done';
                }
            }, 220);
            
            initSse();

            return true;
        } catch (error) {
            authCode = '';
            console.error('Ошибка входа через SPAKE2:', error);
            await invoke('crypto_clear_session').catch(() => {});
            if (currentGen === authGeneration) {
                clearMorphTimer();
                transitionPhase.value = 'idle';
            }
            return false;
        }
    };

    // Запуск прокси-туннеля через Rust Core
    const startProxyTunnel = async (token, wispUrl) => {
        try {
            const info = await invoke('start_tunnel', {
                wispUrl: wispUrl,
                token: token,
            });
            proxyInfo.value = info;
            isProxyReady.value = true;
            console.log('[TAURI PROXY] Локальный прокси запущен:', info);
            return true;
        } catch (err) {
            console.error('[TAURI PROXY ERROR] Ошибка запуска туннеля:', err);
            isProxyReady.value = false;
            throw err;
        }
    };

    // Выход из сессии с зачисткой следов (сначала закрываем вкладки и туннель, затем монтируем FakeChromeView)
    let isLoggingOut = false;
    const logout = async () => {
        if (isLoggingOut) return;
        isLoggingOut = true;
        authGeneration++;
        clearMorphTimer();

        const prevToken = accessToken.value;
        closeSse();
        stopTokenRefreshLoop();
        if (unlistenTunnelAuth) {
            unlistenTunnelAuth();
            unlistenTunnelAuth = null;
        }
        delete axios.defaults.headers.common['Authorization'];
        try {
            const { default: api } = await import('../services/api.js');
            delete api.defaults.headers.common['Authorization'];
        } catch {}

        try {
            await Promise.all([
                invoke('native_exit_fullscreen_if_active').catch(() => {}),
                invoke('native_close_all_tabs').catch((e) => console.error('native_close_all_tabs error:', e)),
                invoke('stop_tunnel').catch((e) => console.error('stop_tunnel error:', e)),
                invoke('crypto_clear_session').catch(() => {}),
            ]);
        } finally {
            const browserStore = useBrowserStore();
            if (browserStore && typeof browserStore.clearUserSession === 'function') {
                browserStore.clearUserSession();
            }

            user.value = null;
            accessToken.value = '';
            refreshToken.value = '';
            isProxyReady.value = false;
            proxyInfo.value = null;
            transitionPhase.value = 'idle';
            decoyInstanceKey.value += 1;
            isLoggingOut = false;
        }

        if (prevToken) {
            axios
                .post(
                    `${getDynamicApiBase()}/api/auth/logout`,
                    {},
                    {
                        headers: { Authorization: `Bearer ${prevToken}` },
                        timeout: 1500,
                    }
                )
                .catch(() => {});
        }
    };

    return {
        user,
        accessToken,
        refreshToken,
        deviceId,
        proxyInfo,
        isProxyReady,
        transitionPhase,
        isDeviceFoundToastVisible,
        decoyInstanceKey,
        loginWithOtp,
        logout,
        initDeviceId,
    };
});