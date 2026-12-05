import axios from 'axios';
import { invoke } from '@tauri-apps/api/core';
import { useAuthStore } from '../stores/auth.store';
import { encryptPayload, decryptPayload } from './crypto';

const API_BASE = import.meta.env.VITE_API_BASE;
const DOMAINS = ['stream', 'cdn', 'media', 'edge', 'assets'];
const getDynamicApiBase = () => {
    const randomSub = DOMAINS[Math.floor(Math.random() * DOMAINS.length)];
    const url = new URL(API_BASE);
    url.hostname = `${randomSub}.${url.hostname}`;
    return url.toString().replace(/\/$/, '');
};

const api = axios.create({
  baseURL: getDynamicApiBase(), // Запросы пойдут на случайный поддомен
  timeout: 10000,
  withCredentials: true,
  responseType: 'blob'
});

let isRefreshing = false;
let failedQueue = [];

const processQueue = (error, token = null) => {
  failedQueue.forEach(prom => {
    if (error) prom.reject(error);
    else prom.resolve(token);
  });
  failedQueue = [];
};

// Шифрование через Rust SessionCryptoManager при наличии SPAKE2-сессии
api.interceptors.request.use(async (config) => {
  if (['post', 'put', 'patch'].includes(config.method) && config.data && typeof config.data === 'object') {
    try {
      const encrypted = await encryptPayload(config.data);
      if (encrypted) {
        config.data = encrypted.bytes;
        config.headers['X-Encrypted-Payload'] = '1';
        config.headers['X-Session-Uid'] = encrypted.sessionUid;
        config.headers['Content-Type'] = 'application/octet-stream';
      }
    } catch (e) {
      console.error('Ошибка шифрования payload:', e);
    }
  }
  return config;
});

api.interceptors.response.use(
  async (response) => {
    if (response.data instanceof Blob) {
      if (response.headers['x-encrypted-payload'] === '1') {
        try {
          const buffer = await response.data.arrayBuffer();
          response.data = await decryptPayload(buffer);
        } catch (e) {
          console.error('Ошибка расшифровки payload:', e);
        }
      } else if (response.data.type.includes('json') || response.data.size > 0) {
        try {
          const text = await response.data.text();
          response.data = JSON.parse(text);
        } catch (_e) {
          try { response.data = await response.data.text(); } catch (_err) {}
        }
      }
    }
    return response;
  },
  async (error) => {
    const originalRequest = error.config || {};

    if (
      error.response?.status === 401 &&
      !originalRequest._retry &&
      !String(originalRequest.url || '').includes('/api/auth/refresh')
    ) {
      if (isRefreshing) {
        return new Promise((resolve, reject) => {
          failedQueue.push({ resolve, reject });
        }).then(token => {
          originalRequest.headers['Authorization'] = 'Bearer ' + token;
          return api(originalRequest);
        }).catch(err => Promise.reject(err));
      }

      originalRequest._retry = true;
      isRefreshing = true;

      try {
        const authStore = useAuthStore();
        const { data } = await api.post('/api/auth/refresh', {
          refresh_token: authStore.refreshToken,
          device_id: authStore.deviceId
        });

        authStore.accessToken = data.accessToken;
        if (data.refreshToken) {
          authStore.refreshToken = data.refreshToken;
        }
        api.defaults.headers.common['Authorization'] = 'Bearer ' + data.accessToken;
        axios.defaults.headers.common['Authorization'] = 'Bearer ' + data.accessToken;
        originalRequest.headers['Authorization'] = 'Bearer ' + data.accessToken;
        invoke('update_tunnel_token', { token: data.accessToken }).catch(() => {});

        processQueue(null, data.accessToken);
        return api(originalRequest);
      } catch (refreshError) {
        processQueue(refreshError, null);
        const authStore = useAuthStore();
        authStore.logout();
        return Promise.reject(refreshError);
      } finally {
        isRefreshing = false;
      }
    }

    return Promise.reject(error);
  }
);

export default api;
