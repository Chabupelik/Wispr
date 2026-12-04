<!-- frontend/src/App.vue -->
<template>
  <div class="h-screen w-screen bg-[#08080a] text-white overflow-hidden font-sans select-none morph-container" :class="{'bg-transparent': isWidget}">
    <DownloadsWidget v-if="widgetName === 'downloads'" />
    <MenuWidget v-else-if="widgetName === 'menu'" />
    <FindWidget v-else-if="widgetName === 'find'" />

    <template v-else>
      <FakeChromeView 
        v-if="!authStore.accessToken || authStore.transitionPhase !== 'done'" 
        :key="authStore.decoyInstanceKey"
        class="morph-layer"
        :class="{ 'morph-fade-out': authStore.transitionPhase === 'morphing' }"
      />

      <BrowserView 
        v-if="authStore.isProxyReady" 
        class="morph-layer"
        :class="{ 'morph-fade-in': authStore.transitionPhase === 'morphing' }"
      />

      <!-- Find Device Toast Notification is now a separate widget window -->
    </template>
  </div>
</template>

<script setup>
import { onMounted, onUnmounted } from 'vue';
import { useAuthStore } from './stores/auth.store';
import FakeChromeView from './views/FakeChromeView.vue';
import BrowserView from './views/BrowserView.vue';
import DownloadsWidget from './views/DownloadsWidget.vue';
import MenuWidget from './views/MenuWidget.vue';
import FindWidget from './views/FindWidget.vue';

const authStore = useAuthStore();

const urlParams = new URLSearchParams(window.location.search);
const widgetName = urlParams.get('widget');
const isWidget = !!widgetName;

import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import api from './services/api';

let unlistenClose = null;

onMounted(async () => {
  if (!isWidget) {
    const appWindow = getCurrentWindow();
    let isClosing = false;
    unlistenClose = await appWindow.onCloseRequested(async (event) => {
      event.preventDefault();
      if (isClosing) return;
      isClosing = true;

      // Hide window & widgets immediately so closing feels instant (0ms)
      await invoke('native_prepare_exit').catch(() => {});

      try {
        const deviceId = authStore.deviceId || 'unknown';
        const browserType = authStore.isProxyReady ? 'hidden' : 'normal';

        await Promise.race([
          api.post(
            '/api/device/event',
            {
              device_id: deviceId,
              event_type: 'close',
              browser_type: browserType
            },
            { timeout: 1000 }
          ),
          new Promise((resolve) => setTimeout(resolve, 1000))
        ]);
      } catch (err) {
        console.error('Failed to log close event:', err);
      } finally {
        authStore.user = null;
        authStore.accessToken = '';
        authStore.refreshToken = '';
        await invoke('force_exit').catch(() => {});
      }
    });
  }
});

onUnmounted(() => {
  if (unlistenClose) {
    unlistenClose();
  }
});
</script>