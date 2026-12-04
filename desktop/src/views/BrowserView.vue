<template>
  <div @mousemove="onGlobalMouseMove" class="flex flex-col h-screen w-screen bg-[#08080a] text-zinc-200 select-none font-sans overflow-hidden">
    
    <!-- HEADER WRAPPER ДЛЯ ИЗМЕРЕНИЯ ВЫСОТЫ -->
    <div 
      ref="headerWrapper" 
      v-show="!isFullscreen || isHeaderRevealed"
      @mouseleave="onHeaderMouseLeave"
      class="flex flex-col w-full shrink-0 z-30 shadow-md relative"
    >
      <!-- 1. ПАНЕЛЬ ВКЛАДОК -->
    <div @mousedown="startDragging" class="flex items-center bg-[#0d0d10] px-2 pt-1.5 border-b border-zinc-800/80 relative z-20 shrink-0 w-full h-11">
      <!-- Left scroll arrow -->
      <button @mousedown.stop v-show="showScrollArrows" @click="scrollTabs(-200)" class="z-10 bg-gradient-to-r from-[#0d0d10] via-[#0d0d10] to-transparent pr-4 text-zinc-500 hover:text-zinc-200">
        <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15 19l-7-7 7-7" /></svg>
      </button>

      <div ref="tabsContainer" class="flex items-center overflow-x-auto scrollbar-hide flex-1 scroll-smooth" style="scrollbar-width: none; -ms-overflow-style: none;">
      <div 
        v-for="(tab, index) in browserStore.tabs" 
        :key="tab.id"
        draggable="true"
        @dragstart="onTabDragStart(index, $event)"
        @dragover.prevent
        @drop="onTabDrop(index)"
        @dragend="draggedTabIndex = -1"
        @mousedown.stop="setActiveTab(tab.id)"
        class="flex items-center justify-between px-3 py-1.5 min-w-[64px] w-[192px] shrink text-xs cursor-pointer rounded-t-xl transition-colors duration-150 mr-1.5 group relative border-t border-x"
        :class="tab.id === browserStore.activeTabId 
          ? 'bg-[#15151b] text-zinc-100 border-zinc-700/80 shadow-sm font-medium' 
          : 'bg-[#0d0d10] text-zinc-500 border-transparent hover:bg-[#121217] hover:text-zinc-300'"
      >
        <div class="flex items-center space-x-2 truncate pr-2 pointer-events-none">
          <div v-if="tab.isLoading" class="w-3.5 h-3.5 border-2 border-emerald-400 border-t-transparent rounded-full animate-spin flex-shrink-0"></div>
          
          <img 
            v-else-if="getTabFavicon(tab)" 
            :src="getTabFavicon(tab)" 
            class="w-3.5 h-3.5 rounded-sm flex-shrink-0 object-contain"
            @error="(e) => onFaviconError(tab)"
          />
          
          <svg v-else class="w-3.5 h-3.5 text-zinc-500 flex-shrink-0 object-contain" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="10"></circle>
            <line x1="2" y1="12" x2="22" y2="12"></line>
            <path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"></path>
          </svg>
          
          <span class="truncate">{{ getTabTitle(tab) }}</span>
        </div>

        <button 
          draggable="false"
          @mousedown.stop
          @click.stop="closeTab(tab.id)" 
          class="text-zinc-500 hover:text-zinc-200 font-medium rounded-md w-4 h-4 flex items-center justify-center hover:bg-zinc-700/50 transition-colors"
        >
          ✕
        </button>
      </div>
      <!-- Новая вкладка (внутри контейнера скролла) -->
      <button 
        @mousedown.stop
        @click="addNewTab" 
        class="ml-0.5 text-zinc-500 hover:text-zinc-200 text-sm w-6 h-6 flex items-center justify-center rounded-lg hover:bg-zinc-800 transition-colors shrink-0"
        title="Новая вкладка"
      >
        +
      </button>
      </div>
      
      <!-- Right scroll arrow -->
      <button @mousedown.stop v-show="showScrollArrows" @click="scrollTabs(200)" class="z-10 bg-gradient-to-l from-[#0d0d10] via-[#0d0d10] to-transparent pl-4 text-zinc-500 hover:text-zinc-200">
        <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 5l7 7-7 7" /></svg>
      </button>

      <!-- Оконные кнопки справа -->
      <div class="ml-auto flex items-center h-full mb-1">
        <button @mousedown.stop @click="minimizeWindow" class="w-9 h-full flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition-colors rounded-md mx-0.5">
          <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M20 12H4" /></svg>
        </button>
        <button @mousedown.stop @click="maximizeWindow" class="w-9 h-full flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition-colors rounded-md mx-0.5">
          <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 8V4m0 0h4M4 4l5 5m11-1V4m0 0h-4m4 0l-5 5M4 16v4m0 0h4m-4 0l5-5m11 5l-5-5m5 5v-4m0 4h-4" /></svg>
        </button>
        <button @mousedown.stop @click="closeWindow" class="w-9 h-full flex items-center justify-center text-zinc-400 hover:text-white hover:bg-red-500 transition-colors rounded-md ml-0.5">
          <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M6 18L18 6M6 6l12 12" /></svg>
        </button>
      </div>
    </div>

    <!-- 2. АДРЕСНАЯ СТРОКА -->
    <div class="flex items-center space-x-2 bg-[#15151b] p-2 border-b border-zinc-800/80 shrink-0">
      
      <div class="flex items-center space-x-1">
        <button @click="goBack" class="p-1.5 text-zinc-400 hover:text-zinc-100 rounded-lg hover:bg-zinc-800 transition-colors" title="Назад">
          <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 12H5"/><path d="M12 19l-7-7 7-7"/></svg>
        </button>

        <button @click="goForward" class="p-1.5 text-zinc-400 hover:text-zinc-100 rounded-lg hover:bg-zinc-800 transition-colors" title="Вперед">
          <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M12 5l7 7-7 7"/></svg>
        </button>

        <button @click="reloadCurrentTab" class="p-1.5 text-zinc-400 hover:text-zinc-100 rounded-lg hover:bg-zinc-800 transition-colors" title="Обновить">
          <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>
        </button>
      </div>
      
      <form @submit.prevent="navigate" class="flex-1 flex">
        <div class="relative w-full flex items-center">
          <span class="absolute left-3 text-emerald-400">
            <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 15v2m-6 4h12a2 2 0 002-2v-6a2 2 0 00-2-2H6a2 2 0 00-2 2v6a2 2 0 002 2zm10-10V7a4 4 0 00-8 0v4h8z" />
            </svg>
          </span>
          <input 
            ref="urlInputRef"
            v-model="inputUrl" 
            type="text" 
            placeholder="Введите URL-адрес или поисковый запрос..."
            @keydown.escape="cancelUrlEdit"
            class="w-full bg-[#0d0d11] text-zinc-200 border border-zinc-800 rounded-xl pl-9 pr-24 py-1.5 focus:outline-none focus:border-zinc-600 text-xs transition-all placeholder-zinc-600 shadow-inner"
          >
          <span class="absolute right-3 text-[10px] font-mono text-emerald-500/80 select-none hidden sm:inline">
            CHROMIUM ENGINE
          </span>
        </div>
      </form>

      <!-- Дополнительные элементы управления: Масштаб и Загрузки -->
      <div class="flex items-center space-x-1 pl-1">
        
        <!-- Кнопки масштаба (Zoom) -->
        <div class="flex items-center bg-[#101015] border border-zinc-800/80 rounded-lg p-0.5 text-zinc-400">
          <button 
            @click="zoomOut" 
            class="w-6 h-6 flex items-center justify-center hover:text-zinc-100 hover:bg-zinc-800/60 rounded text-xs transition-colors"
            title="Уменьшить масштаб (Ctrl -)"
          >
            -
          </button>
          
          <button 
            @click="zoomReset" 
            class="px-1.5 h-6 flex items-center justify-center text-[11px] font-mono hover:text-zinc-100 rounded transition-colors"
            :class="activeZoom !== 1.0 ? 'text-emerald-400 font-semibold' : 'text-zinc-400'"
            title="Сбросить масштаб (Ctrl 0)"
          >
            {{ Math.round(activeZoom * 100) }}%
          </button>

          <button 
            @click="zoomIn" 
            class="w-6 h-6 flex items-center justify-center hover:text-zinc-100 hover:bg-zinc-800/60 rounded text-xs transition-colors"
            title="Увеличить масштаб (Ctrl +)"
          >
            +
          </button>
        </div>

        <!-- Кнопка Полноэкранного режима (F11) -->
        <button 
          @click="toggleFullscreen" 
          class="p-1.5 rounded-lg hover:bg-zinc-800 transition-colors flex items-center justify-center"
          :class="isFullscreen ? 'text-emerald-400 bg-zinc-800/60' : 'text-zinc-400 hover:text-zinc-100'"
          :title="isFullscreen ? 'Выйти из полноэкранного режима (F11)' : 'Полноэкранный режим (F11)'"
        >
          <svg v-if="!isFullscreen" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 8V4m0 0h4M4 4l5 5m11-1V4m0 0h-4m4 0l-5 5M4 16v4m0 0h4m-4 0l5-5m11 5l-5-5m5 5v-4m0 4h-4" />
          </svg>
          <svg v-else class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 4v4H5m4 0L4 3m11 1v4h4m-4 0l5-5m-5 11v4h4m-4-4l5 5M9 15v4H5m4-4l-5 5" />
          </svg>
        </button>

        <!-- Кнопка Загрузок (Downloads) с круговым прогрессом и галочкой -->
        <button 
          ref="downloadBtnRef"
          @mousedown.stop.prevent="toggleDownloadsWidget" 
          class="w-8 h-8 rounded-lg hover:bg-zinc-800 transition-colors relative flex items-center justify-center shrink-0"
          :class="[
            isDownloadsOpen || downloadProgressState.activeCount > 0 || downloadCompletionStatus === 'completed'
              ? 'text-emerald-400 bg-zinc-800/40'
              : downloadCompletionStatus === 'error'
                ? 'text-red-400 bg-red-500/10'
                : sessionDownloads.length > 0
                  ? 'text-emerald-400'
                  : 'text-zinc-400 hover:text-zinc-100'
          ]"
          :title="downloadButtonTitle"
        >
          <!-- Круговой прогресс загрузки / кольцо завершения -->
          <svg
            v-if="downloadProgressState.activeCount > 0 || downloadCompletionStatus"
            viewBox="0 0 32 32"
            class="w-7 h-7 absolute inset-0.5 pointer-events-none"
            :class="{ 'dl-ring-spin': downloadProgressState.activeCount > 0 && downloadProgressState.indeterminate }"
          >
            <circle
              cx="16"
              cy="16"
              r="13"
              fill="none"
              :stroke="downloadCompletionStatus === 'error' ? 'rgba(248, 113, 113, 0.25)' : 'rgba(16, 185, 129, 0.2)'"
              stroke-width="2"
            />
            <circle
              cx="16"
              cy="16"
              r="13"
              fill="none"
              :stroke="downloadCompletionStatus === 'error' ? '#f87171' : '#10b981'"
              stroke-width="2"
              stroke-linecap="round"
              :stroke-dasharray="DOWNLOAD_RING_CIRCUMFERENCE"
              :stroke-dashoffset="downloadRingOffset"
              transform="rotate(-90 16 16)"
              class="transition-[stroke-dashoffset] duration-150 ease-out"
            />
          </svg>

          <!-- Иконка статуса в центре кнопки -->
          <svg
            v-if="downloadCompletionStatus === 'completed'"
            class="w-3.5 h-3.5 text-emerald-400 dl-check-pop"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
          >
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2.8" d="M5 13l4 4L19 7" />
          </svg>
          <svg
            v-else-if="downloadCompletionStatus === 'error'"
            class="w-3.5 h-3.5 text-red-400"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
          >
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2.5" d="M12 8v4m0 4h.01" />
          </svg>
          <svg
            v-else
            class="w-3.5 h-3.5"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
          >
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2.1" d="M4 16v1a3 3 0 003 3h10a3 3 0 003-3v-1m-4-4l-4 4m0 0l-4-4m4 4V4" />
          </svg>

          <span 
            v-if="sessionDownloads.length > 0" 
            class="absolute -top-1 -right-1 bg-emerald-500 text-zinc-950 font-bold text-[9px] min-w-4 h-4 px-1 rounded-full flex items-center justify-center shadow"
          >
            {{ downloadProgressState.activeCount > 0 ? downloadProgressState.activeCount : sessionDownloads.length }}
          </span>
        </button>
        <span class="sr-only" aria-live="polite">{{ downloadAnnouncement }}</span>

        <!-- Кнопка Выхода (Вернуться в обычный браузер) -->
        <button 
          @click="handleLogout" 
          class="ml-2 pl-2.5 pr-3 py-1.5 flex items-center justify-center space-x-1.5 bg-gradient-to-r from-red-500/10 to-orange-500/10 hover:from-red-500/20 hover:to-orange-500/20 border border-red-500/20 hover:border-red-500/40 text-red-400 hover:text-red-300 rounded-lg transition-all shadow-sm group"
          title="Вернуться в обычный браузер"
        >
          <svg class="w-3.5 h-3.5 group-hover:-translate-x-0.5 transition-transform" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M17 16l4-4m0 0l-4-4m4 4H7m6 4v1a3 3 0 01-3 3H6a3 3 0 01-3-3V7a3 3 0 013-3h4a3 3 0 013 3v1" />
          </svg>
          <span class="text-[11px] font-medium tracking-wide">ВЫЙТИ</span>
        </button>

      </div>
    </div>

    <!-- ВЫЕЗЖАЮЩАЯ ПАНЕЛЬ ЗАГРУЗОК И ПОЛНОШИРИННЫЙ БАННЕР ПЕРЕНЕСЕНЫ В ИНДИКАТОР ТУЛБАРА И ВИДЖЕТ -->

      <!-- ПОЛОСА ПРОГРЕССА ЗАГРУЗКИ СТРАНИЦЫ -->
      <div
        v-show="progressVisible"
        class="absolute bottom-0 left-0 right-0 h-[2px] bg-transparent pointer-events-none z-50 overflow-hidden"
      >
        <div
          class="h-full bg-gradient-to-r from-emerald-500 via-teal-400 to-emerald-300 shadow-[0_0_8px_rgba(16,185,129,0.8)] transition-all duration-200 ease-out"
          :style="{ width: `${progressPercent}%`, opacity: progressPercent >= 100 ? 0 : 1 }"
        ></div>
      </div>

    </div> <!-- END HEADER WRAPPER -->

    <!-- 3. СТАРТОВАЯ СТРАНИЦА (Отображается когда вкладка пустая) -->
    <div v-show="isCurrentStartPage" class="flex-1 bg-[#08080a] relative overflow-hidden flex flex-col items-center justify-center px-4">
      
      <div class="w-full max-w-2xl flex flex-col items-center py-6">
        
        <div class="flex flex-col items-center mb-7 text-center">
          <div class="w-12 h-12 bg-[#111115] border border-zinc-700/80 rounded-2xl flex items-center justify-center text-zinc-100 mb-3 shadow-xl">
            <svg class="w-6 h-6" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75" d="M12 15v2m-6 4h12a2 2 0 002-2v-6a2 2 0 00-2-2H6a2 2 0 00-2 2v6a2 2 0 002 2zm10-10V7a4 4 0 00-8 0v4h8z" />
            </svg>
          </div>
          <h1 class="text-2xl font-bold text-zinc-100 tracking-tight">Chabupelik Browser</h1>
        </div>

        <!-- Поисковая строка -->
        <form @submit.prevent="handleStartPageSearch" class="w-full flex items-center bg-[#111116] border border-zinc-700/80 rounded-2xl p-1.5 shadow-2xl focus-within:border-zinc-500 transition-all mb-8">
          <span class="pl-3.5 pr-2 text-zinc-500">
            <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z" />
            </svg>
          </span>
          <input v-model="startPageInput" type="text" placeholder="Поиск в интернете или ввод URL..." class="w-full bg-transparent text-zinc-100 placeholder-zinc-500 text-xs focus:outline-none px-2 py-2" autofocus />
          
          <button type="submit" class="bg-zinc-100 hover:bg-white text-zinc-950 p-2.5 rounded-xl transition-all shadow-md active:scale-95 shrink-0 flex items-center justify-center ml-1" title="Искать">
            <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2.5" d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z" />
            </svg>
          </button>
        </form>



      </div>
    </div>

  </div>
</template>

<script setup>
import { ref, computed, watch, onMounted, onUnmounted } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useAuthStore } from '../stores/auth.store';
import { useBrowserStore } from '../stores/browser.store';

const updateAppTitle = (title) => {
  invoke('native_set_window_title', { title: `${title || 'Новая вкладка'} - Google Chrome` })
    .catch((e) => console.error(`Error setting title: ${e}`));
};

const headerWrapper = ref(null);
let resizeObserver = null;
let tabResizeObserver = null;

const minimizeWindow = () => invoke('native_minimize_window');
const maximizeWindow = () => invoke('native_maximize_window');
const closeWindow = () => invoke('native_close_window');
const startDragging = () => invoke('native_start_dragging');

const authStore = useAuthStore();
const browserStore = useBrowserStore();
const tabsContainer = ref(null);
const showScrollArrows = ref(false);

const checkScrollArrows = () => {
  if (tabsContainer.value) {
    showScrollArrows.value = tabsContainer.value.scrollWidth > tabsContainer.value.clientWidth;
  }
};

// Zoom State & Controls
const tabZooms = ref({});

const activeZoom = computed(() => {
  const tabId = browserStore.activeTabId;
  return tabZooms.value[tabId] || 1.0;
});

const setZoom = async (factor) => {
  const tabId = browserStore.activeTabId;
  if (!tabId) return;
  const clamped = Math.round(Math.min(2.5, Math.max(0.5, factor)) * 10) / 10;
  tabZooms.value[tabId] = clamped;
  try {
    await invoke('native_set_zoom', { tabId, zoomFactor: clamped });
  } catch (err) {
    console.error('Error setting zoom:', err);
  }
};

const zoomIn = () => setZoom(activeZoom.value + 0.1);
const zoomOut = () => setZoom(activeZoom.value - 0.1);
const zoomReset = () => setZoom(1.0);

const isFullscreen = ref(false);
const isHeaderRevealed = ref(false);
const measuredHeaderHeight = ref(84);

const setHeaderVisible = async (visible) => {
  if (!isFullscreen.value) return;
  isHeaderRevealed.value = visible;
  const height = visible ? (measuredHeaderHeight.value || 84) : 0;
  try {
    await invoke('native_update_top_bar_height', { height });
  } catch (err) {
    console.error('Error updating top bar height:', err);
  }
};

const toggleFullscreen = async () => {
  try {
    const nextState = await invoke('native_toggle_fullscreen');
    isFullscreen.value = nextState;
    if (nextState) {
      isHeaderRevealed.value = false;
      await invoke('native_update_top_bar_height', { height: 0 }).catch(() => {});
    } else {
      isHeaderRevealed.value = true;
      await invoke('native_update_top_bar_height', { height: measuredHeaderHeight.value || 84 }).catch(() => {});
    }
  } catch (err) {
    console.error('Error toggling fullscreen:', err);
  }
};

const onHeaderMouseLeave = () => {
  if (isFullscreen.value && !isDownloadsOpen.value) {
    setHeaderVisible(false);
  }
};

const onGlobalMouseMove = (e) => {
  if (isFullscreen.value && !isHeaderRevealed.value && e.clientY <= 3) {
    setHeaderVisible(true);
  }
};

const handleGlobalKeydown = (e) => {
  if (e.key === 'F11') {
    e.preventDefault();
    toggleFullscreen();
    return;
  }
  if (e.key === 'Escape' && isFullscreen.value) {
    e.preventDefault();
    invoke('native_exit_fullscreen_if_active').then(() => {
      isFullscreen.value = false;
      isHeaderRevealed.value = true;
    }).catch(console.error);
    return;
  }
  if (e.ctrlKey || e.metaKey) {
    if (e.key === '=' || e.key === '+') {
      e.preventDefault();
      zoomIn();
    } else if (e.key === '-' || e.key === '_') {
      e.preventDefault();
      zoomOut();
    } else if (e.key === '0') {
      e.preventDefault();
      zoomReset();
    }
  }
};

const DOWNLOAD_RING_CIRCUMFERENCE = 2 * Math.PI * 13;
const sessionDownloads = ref([]);
const cachedDownloadsDir = ref('');
const isDownloadsOpen = ref(false); // Used just for button active state
const downloadBtnRef = ref(null);
const downloadCompletionStatus = ref(null); // null | 'completed' | 'error'
const lastCompletedFilename = ref('');
const downloadAnnouncement = ref('');
let downloadStatusTimer = null;

const activeDownloads = computed(() =>
  sessionDownloads.value.filter((d) => d.status === 'downloading')
);

const downloadProgressState = computed(() => {
  const active = activeDownloads.value;
  if (active.length === 0) {
    return { activeCount: 0, indeterminate: false, percent: 0 };
  }
  let knownTotal = 0;
  let knownReceived = 0;
  let hasUnknown = false;
  for (const d of active) {
    if (d.totalBytes > 0) {
      knownTotal += d.totalBytes;
      knownReceived += Math.min(d.receivedBytes || 0, d.totalBytes);
    } else {
      hasUnknown = true;
    }
  }
  if (knownTotal <= 0 || hasUnknown) {
    const partial = knownTotal > 0 ? Math.round((knownReceived / knownTotal) * 100) : 0;
    return { activeCount: active.length, indeterminate: true, percent: partial };
  }
  const pct = Math.max(4, Math.min(100, Math.round((knownReceived / knownTotal) * 100)));
  return { activeCount: active.length, indeterminate: false, percent: pct };
});

const downloadRingOffset = computed(() => {
  if (downloadCompletionStatus.value) return 0;
  const pct = downloadProgressState.value.indeterminate
    ? 28
    : downloadProgressState.value.percent;
  return DOWNLOAD_RING_CIRCUMFERENCE * (1 - pct / 100);
});

const downloadButtonTitle = computed(() => {
  if (downloadProgressState.value.activeCount > 0) {
    return downloadProgressState.value.indeterminate
      ? `Загрузка файлов (${downloadProgressState.value.activeCount})`
      : `Загрузка: ${downloadProgressState.value.percent}%`;
  }
  if (downloadCompletionStatus.value === 'completed' && lastCompletedFilename.value) {
    return `Файл сохранён: ${lastCompletedFilename.value}`;
  }
  if (downloadCompletionStatus.value === 'error' && lastCompletedFilename.value) {
    return `Ошибка загрузки: ${lastCompletedFilename.value}`;
  }
  return 'Загрузки текущей сессии';
});

const channel = new BroadcastChannel('downloads-channel');
const syncDownloadsToWidget = () => {
  channel.postMessage({ type: 'sync', data: JSON.parse(JSON.stringify(sessionDownloads.value)) });
};

const toggleDownloadsWidget = async () => {
  try {
    const visible = await invoke('native_toggle_widget', { label: 'downloads-widget', width: 380, forceOpen: false });
    isDownloadsOpen.value = !!visible;
  } catch (err) {
    console.error('Ошибка переключения виджета загрузок:', err);
  }
};

const triggerDownloadCompletionFlash = (filename, success) => {
  if (downloadStatusTimer) {
    clearTimeout(downloadStatusTimer);
    downloadStatusTimer = null;
  }
  lastCompletedFilename.value = filename || '';
  downloadCompletionStatus.value = success ? 'completed' : 'error';
  downloadAnnouncement.value = success
    ? `Файл сохранён: ${filename}`
    : `Ошибка загрузки: ${filename}`;
  downloadStatusTimer = setTimeout(() => {
    downloadCompletionStatus.value = null;
    downloadStatusTimer = null;
  }, 4500);
};

const normalizePathKey = (p) => (p || '').trim().toLowerCase();

const findDownloadEntry = (path, url, preferActive = true) => {
  const pathKey = normalizePathKey(path);
  if (pathKey) {
    const exactActive = sessionDownloads.value.find(
      (d) => normalizePathKey(d.path) === pathKey && d.status === 'downloading'
    );
    if (exactActive) return exactActive;
    if (!preferActive) {
      const exactAny = sessionDownloads.value.find((d) => normalizePathKey(d.path) === pathKey);
      if (exactAny) return exactAny;
    }
  }
  if (url) {
    const byUrlActive = sessionDownloads.value.find(
      (d) => d.url === url && d.status === 'downloading'
    );
    if (byUrlActive) return byUrlActive;
  }
  if (preferActive) {
    return sessionDownloads.value.find((d) => d.status === 'downloading') || null;
  }
  return null;
};

const handleNewDownload = (data) => {
  const fileName = data.filename || 'download';
  const fullPath = data.path || (cachedDownloadsDir.value ? `${cachedDownloadsDir.value}\\${fileName}` : fileName);

  const item = {
    id: `${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
    filename: fileName,
    url: data.url || '',
    path: fullPath,
    time: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
    status: 'downloading',
    receivedBytes: 0,
    totalBytes: 0,
  };

  sessionDownloads.value.unshift(item);
  if (downloadStatusTimer) {
    clearTimeout(downloadStatusTimer);
    downloadStatusTimer = null;
    downloadCompletionStatus.value = null;
  }
  syncDownloadsToWidget();
};

channel.onmessage = (e) => {
  if (e.data.type === 'request-sync') {
    syncDownloadsToWidget();
  } else if (e.data.type === 'clear') {
    sessionDownloads.value = [];
  } else if (e.data.type === 'widget-closed') {
    isDownloadsOpen.value = false;
  }
};

const closeWidgetExternally = () => {
  if (!isDownloadsOpen.value) return;
  isDownloadsOpen.value = false;
  invoke('native_hide_widget', { label: 'downloads-widget' }).catch(() => {});
};

const handleMainWindowMousedown = (e) => {
  if (isDownloadsOpen.value && downloadBtnRef.value && !downloadBtnRef.value.contains(e.target)) {
    closeWidgetExternally();
  }
};

let unlistenFns = [];

onMounted(async () => {
  try {
    if (!authStore.deviceId) {
      await authStore.initDeviceId();
    }
  } catch (err) {
    console.error("Failed to init device ID in BrowserView:", err);
  }
  invoke('native_get_downloads_dir').then((dir) => {
    if (dir) cachedDownloadsDir.value = dir;
  }).catch(() => {});

  if (tabsContainer.value) {
    tabResizeObserver = new ResizeObserver(() => checkScrollArrows());
    tabResizeObserver.observe(tabsContainer.value);
  }
  
  window.addEventListener('resize', checkScrollArrows);
  window.addEventListener('keydown', handleGlobalKeydown);
  window.addEventListener('mousedown', handleMainWindowMousedown);

  unlistenFns.push(await listen('widget-visibility-changed', (event) => {
    const { label, visible } = event.payload || {};
    if (label === 'downloads-widget') {
      isDownloadsOpen.value = !!visible;
    }
  }));

  const activeTab = browserStore.tabs.find(t => t.id === browserStore.activeTabId);
  if (activeTab && activeTab.url && activeTab.url !== 'about:blank') {
    invoke('native_navigate_tab', { tabId: activeTab.id, url: activeTab.url }).catch(console.error);
  }
  
  let lastSentHeight = -1;
  const sendTopBarHeight = (h) => {
    if (h === lastSentHeight) return;
    lastSentHeight = h;
    invoke('native_update_top_bar_height', { height: h }).catch(console.error);
  };

  // Инициализация ResizeObserver для передачи высоты Header'а в Rust
  resizeObserver = new ResizeObserver((entries) => {
    for (let entry of entries) {
      if (entry.target === headerWrapper.value) {
        const height = entry.contentRect.height;
        if (height > 0) {
          measuredHeaderHeight.value = height;
        }
        if (!isFullscreen.value || isHeaderRevealed.value) {
          sendTopBarHeight(height);
        } else {
          sendTopBarHeight(0);
        }
      }
    }
  });
  if (headerWrapper.value) {
    resizeObserver.observe(headerWrapper.value);
  }

  invoke('native_is_fullscreen').then((fs) => {
    isFullscreen.value = !!fs;
  }).catch(() => {});

  unlistenFns.push(await listen('fullscreen-changed', (event) => {
    isFullscreen.value = !!event.payload;
    if (isFullscreen.value) {
      isHeaderRevealed.value = false;
      sendTopBarHeight(0);
    } else {
      isHeaderRevealed.value = true;
      sendTopBarHeight(measuredHeaderHeight.value || 84);
    }
  }));

  unlistenFns.push(await listen('show-fullscreen-header', (event) => {
    if (isFullscreen.value && !isHeaderRevealed.value) {
      setHeaderVisible(true);
    }
  }));

  // Подписка на события загрузки страниц из Rust
  unlistenFns.push(await listen('webview-loading', (event) => {
    const { tabId, url } = event.payload || {};
    const tab = browserStore.tabs.find(t => t.id === tabId);
    if (tab) {
      tab.isLoading = true;
      if (browserStore.activeTabId === tabId && url && url !== 'about:blank' && !isUrlInputFocused()) {
        inputUrl.value = formatDisplayUrl(url);
      }
    }
  }));

  unlistenFns.push(await listen('webview-url-changed', (event) => {
    const { tabId, url } = event.payload || {};
    const tab = browserStore.tabs.find(t => t.id === tabId);
    if (tab && url && url !== 'about:blank') {
      tab.url = url;
      if (browserStore.activeTabId === tabId && !isUrlInputFocused()) {
        inputUrl.value = formatDisplayUrl(url);
      }
    }
  }));

  unlistenFns.push(await listen('webview-navigation-completed', (event) => {
    const { tabId, url, success } = event.payload || {};
    const tab = browserStore.tabs.find(t => t.id === tabId);
    if (tab) {
      tab.isLoading = false;
      if (success && url && url !== 'about:blank') {
        tab.url = url;
        if (!url.startsWith('data:')) {
          tab.hasCommittedPage = true;
        }
        if (browserStore.activeTabId === tabId && !isUrlInputFocused()) {
          inputUrl.value = formatDisplayUrl(url);
        }
      }
    }
  }));

  unlistenFns.push(await listen('webview-loaded', (event) => {
    const { tabId, url } = event.payload || {};
    const tab = browserStore.tabs.find(t => t.id === tabId);
    if (tab) {
      tab.isLoading = false;
      if (url && url !== 'about:blank' && tab.hasCommittedPage) {
        tab.url = url;
      }
      if (browserStore.activeTabId === tabId && url && url !== 'about:blank' && !isUrlInputFocused()) {
        inputUrl.value = formatDisplayUrl(url);
      }
    }
  }));

  unlistenFns.push(await listen('webview-title-changed', (event) => {
    const { tabId, tab_id, title } = event.payload || {};
    const tId = tabId || tab_id;
    const tab = browserStore.tabs.find(t => t.id === tId);
    if (tab && title && title.trim()) {
      tab.title = title.trim();
      if (browserStore.activeTabId === tId) {
        updateAppTitle(tab.title);
      }
    }
  }));

  unlistenFns.push(await listen('webview-favicon-changed', (event) => {
    const { tab_id, favicon } = event.payload || {};
    if (tab_id && favicon) {
      const tab = browserStore.tabs.find(t => t.id === tab_id);
      if (tab) {
        tab.favicon = favicon;
      }
    }
  }));

  unlistenFns.push(await listen('webview-download-started', (event) => {
    const { tabId, url, filename, path } = event.payload || {};
    handleNewDownload({ url, filename: filename || 'file', path: path || '' });

    const targetTab = (tabId && browserStore.tabs.find(t => t.id === tabId)) || null;
    if (targetTab) {
      targetTab.isLoading = false;
      if (!targetTab.hasCommittedPage) {
        if (browserStore.tabs.length > 1) {
          closeTab(targetTab.id, true);
        } else {
          targetTab.url = '';
          targetTab.title = 'Новая вкладка';
          if (browserStore.activeTabId === targetTab.id) {
            inputUrl.value = '';
          }
          invoke('native_navigate_tab', { tabId: targetTab.id, url: '' }).catch(() => {});
        }
      }
    }
  }));

  unlistenFns.push(await listen('webview-download-progress', (event) => {
    const { url, path, receivedBytes, totalBytes } = event.payload || {};
    const dl = findDownloadEntry(path, url, true);
    if (dl) {
      if (typeof receivedBytes === 'number' && receivedBytes >= 0) {
        dl.receivedBytes = Math.max(dl.receivedBytes || 0, receivedBytes);
      }
      if (typeof totalBytes === 'number' && totalBytes > 0) {
        dl.totalBytes = Math.max(dl.totalBytes || 0, totalBytes);
      }
      if (path && !dl.path) {
        dl.path = path;
      }
      syncDownloadsToWidget();
    }
  }));

  unlistenFns.push(await listen('webview-download-finished', (event) => {
    const { url, success, path, sizeBytes, receivedBytes, totalBytes } = event.payload || {};
    const dl = findDownloadEntry(path, url, true) || findDownloadEntry(path, url, false);
    if (dl) {
      const wasDownloading = dl.status === 'downloading';
      const resolvedSize = Math.max(
        sizeBytes || 0,
        totalBytes || 0,
        receivedBytes || 0,
        dl.totalBytes || 0,
        dl.receivedBytes || 0
      );
      if (resolvedSize > 0) {
        dl.totalBytes = resolvedSize;
        if (success) {
          dl.receivedBytes = resolvedSize;
        }
      }
      if (!success && typeof receivedBytes === 'number' && receivedBytes > 0) {
        dl.receivedBytes = Math.max(dl.receivedBytes || 0, receivedBytes);
      }
      if (path) dl.path = path;
      if (wasDownloading) {
        dl.status = success ? 'completed' : 'error';
        triggerDownloadCompletionFlash(dl.filename, !!success);
      }
      syncDownloadsToWidget();
    }
  }));

  // Открытие новой вкладки по запросу из WebView (window.open / target=_blank)
  unlistenFns.push(await listen('open-new-tab', (event) => {
    const { url } = event.payload || {};
    if (!url) return;
    browserStore.addTab(url, browserStore.activeTabId);
  }));
});

onUnmounted(() => {
  if (downloadStatusTimer) {
    clearTimeout(downloadStatusTimer);
    downloadStatusTimer = null;
  }
  if (progressTimer) {
    clearInterval(progressTimer);
    progressTimer = null;
  }
  if (progressHideTimer) {
    clearTimeout(progressHideTimer);
    progressHideTimer = null;
  }
  if (tabResizeObserver) {
    tabResizeObserver.disconnect();
  }
  window.removeEventListener('resize', checkScrollArrows);
  window.removeEventListener('keydown', handleGlobalKeydown);
  window.removeEventListener('mousedown', handleMainWindowMousedown);
  unlistenFns.forEach(u => {
    if (typeof u === 'function') u();
  });
  unlistenFns = [];
  channel.close();

  if (resizeObserver && headerWrapper.value) {
    resizeObserver.unobserve(headerWrapper.value);
  }
});

watch(() => browserStore.tabs.length, () => {
  setTimeout(checkScrollArrows, 50);
});

const scrollTabs = (offset) => {
  if (tabsContainer.value) {
    tabsContainer.value.scrollBy({ left: offset, behavior: 'smooth' });
  }
};
const formatDisplayUrl = (url) => {
  if (!url) return '';
  let display = url;
  if (display.startsWith('http://')) display = display.substring(7);
  else if (display.startsWith('https://')) display = display.substring(8);
  if (display.startsWith('www.')) display = display.substring(4);
  try {
    const parsed = new URL(url);
    if (parsed.pathname === '/' && !parsed.search && !parsed.hash && display.endsWith('/')) {
      display = display.slice(0, -1);
    }
  } catch (_) {
    if (display.endsWith('/')) display = display.slice(0, -1);
  }
  display = display.replace(/(?:%[0-9A-Fa-f]{2})+/g, (seq) => {
    try {
      const dec = decodeURIComponent(seq);
      return /\s/.test(dec) ? seq : dec;
    } catch (_) {
      return seq;
    }
  });
  return display;
};
const urlInputRef = ref(null);
const inputUrl = ref('');
const startPageInput = ref('');
const failedFavicons = ref(new Set());

const isUrlInputFocused = () => document.hasFocus() && document.activeElement === urlInputRef.value;

const cancelUrlEdit = () => {
  urlInputRef.value?.blur();
  const activeTab = browserStore.tabs.find(t => t.id === browserStore.activeTabId);
  if (activeTab) {
    inputUrl.value = formatDisplayUrl(activeTab.url || '');
  }
};

// Tab drag-and-drop reordering
const draggedTabIndex = ref(-1);
const onTabDragStart = (index, event) => {
  draggedTabIndex.value = index;
  if (event?.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', String(index));
  }
};
const onTabDrop = (toIndex) => {
  if (draggedTabIndex.value !== -1 && draggedTabIndex.value !== toIndex) {
    browserStore.moveTab(draggedTabIndex.value, toIndex);
  }
  draggedTabIndex.value = -1;
};

// Top loading progress bar
const progressPercent = ref(0);
const progressVisible = ref(false);
let progressTimer = null;
let progressHideTimer = null;

const isActiveTabLoading = computed(() => {
  const activeTab = browserStore.tabs.find(t => t.id === browserStore.activeTabId);
  return !!activeTab?.isLoading;
});

watch(
  isActiveTabLoading,
  (loading) => {
    if (progressTimer) {
      clearInterval(progressTimer);
      progressTimer = null;
    }
    if (progressHideTimer) {
      clearTimeout(progressHideTimer);
      progressHideTimer = null;
    }

    if (loading) {
      progressPercent.value = 18;
      progressVisible.value = true;
      progressTimer = setInterval(() => {
        if (progressPercent.value < 88) {
          progressPercent.value = Math.min(88, progressPercent.value + (90 - progressPercent.value) * 0.16);
        }
      }, 220);
    } else if (progressVisible.value) {
      progressPercent.value = 100;
      progressHideTimer = setTimeout(() => {
        progressVisible.value = false;
        progressPercent.value = 0;
      }, 220);
    }
  },
  { immediate: true }
);

const isCurrentStartPage = computed(() => {
  const activeTab = browserStore.tabs.find(t => t.id === browserStore.activeTabId);
  return !activeTab || !activeTab.url || activeTab.url === '' || activeTab.url === 'about:blank';
});

watch(() => browserStore.activeTabId, async (newId) => {
  const activeTab = browserStore.tabs.find(t => t.id === newId);
  if (activeTab) {
    updateAppTitle(activeTab.title);
    inputUrl.value = formatDisplayUrl(activeTab.url || '');
    startPageInput.value = '';
    if (!activeTab.url || activeTab.url === 'about:blank') {
      invoke('native_navigate_tab', { tabId: newId, url: '' }).catch(() => {});
      return;
    }
    try {
      await invoke('native_switch_tab', { tabId: newId });
      // Восстановить масштаб вкладки
      const zoom = tabZooms.value[newId] || 1.0;
      await invoke('native_set_zoom', { tabId: newId, zoomFactor: zoom });
    } catch (e) {
      if (e === 'NOT_FOUND' && activeTab.url && activeTab.url !== 'about:blank') {
        activeTab.isLoading = true;
        invoke('native_navigate_tab', { tabId: newId, url: activeTab.url }).catch(() => {
          activeTab.isLoading = false;
        });
      }
    }
  }
}, { immediate: true });

const navigate = async () => {
  urlInputRef.value?.blur();
  processNavigation(browserStore.activeTabId, inputUrl.value);
};

const handleStartPageSearch = () => {
  processNavigation(browserStore.activeTabId, startPageInput.value);
};

const openUrlInActiveTab = (url) => {
  processNavigation(browserStore.activeTabId, url);
};

const processNavigation = async (tabId, targetUrl) => {
  if (!targetUrl.trim()) return;
  
  let url = targetUrl.trim();
  if (!url.startsWith('http://') && !url.startsWith('https://')) {
    if (url.includes('.') && !url.includes(' ')) {
      url = `https://${url}`;
    } else {
      url = `https://duckduckgo.com/?q=${encodeURIComponent(url)}`;
    }
  }

  const tab = browserStore.tabs.find(t => t.id === tabId);
  if (tab) {
    tab.isLoading = true;
    tab.url = url;
  }
  
  if (tabId === browserStore.activeTabId) {
    inputUrl.value = formatDisplayUrl(url);
  }
  
  try {
    await invoke('native_navigate_tab', { tabId, url });
    
    setTimeout(() => {
      const currentTab = browserStore.tabs.find(t => t.id === tabId);
      if (currentTab && currentTab.isLoading) {
        currentTab.isLoading = false;
      }
    }, 15000);
    
  } catch (err) {
    console.error('Ошибка навигации нативного Webview:', err);
    if (tab) tab.isLoading = false;
  }
};

const setActiveTab = (id) => {
  browserStore.setActiveTab(id);
};

const closeTab = (id, preferOpener = false) => {
  browserStore.closeTab(id, preferOpener);
  invoke('native_close_tab', { tabId: id }).catch(() => {});
};

const goBack = () => {
  invoke('native_go_back', { tabId: browserStore.activeTabId }).catch(console.error);
};

const goForward = () => {
  invoke('native_go_forward', { tabId: browserStore.activeTabId }).catch(console.error);
};

const reloadCurrentTab = () => {
  const activeTab = browserStore.tabs.find(t => t.id === browserStore.activeTabId);
  if (activeTab && activeTab.url && activeTab.url !== 'about:blank') {
    activeTab.isLoading = true;
    const reloadId = activeTab.id;
    setTimeout(() => {
      const current = browserStore.tabs.find(t => t.id === reloadId);
      if (current && current.isLoading) current.isLoading = false;
    }, 15000);
  }
  invoke('native_reload', { tabId: browserStore.activeTabId }).catch(console.error);
};

const addNewTab = () => {
  browserStore.addTab('');
};

const getTabFavicon = (tab) => {
  if (failedFavicons.value.has(tab.id) || !tab.url || tab.url.startsWith('about:')) return null;
  if (tab.favicon) return tab.favicon; // Использовать нативную иконку, если есть
  
  try {
    const url = new URL(tab.url);
    return `https://www.google.com/s2/favicons?domain=${url.hostname}&sz=128`;
  } catch (e) {
    return null;
  }
};

const onFaviconError = (tab) => {
  if (tab && tab.id) failedFavicons.value.add(tab.id);
};

const getTabTitle = (tab) => {
  if (tab.title && tab.title.trim() !== '' && tab.title !== 'Новая вкладка') return tab.title;
  if (!tab.url || tab.url === 'about:blank') return 'Новая вкладка';
  return extractHostname(tab.url);
};

const extractHostname = (urlStr) => {
  try {
    const u = new URL(urlStr);
    return u.hostname.replace('www.', '');
  } catch (e) {
    return urlStr;
  }
};

const handleLogout = async () => {
  await authStore.logout();
};
</script>

<style scoped>
@keyframes dl-ring-rotate {
  to {
    transform: rotate(360deg);
  }
}

@keyframes dl-check-scale {
  0% {
    transform: scale(0.6);
    opacity: 0.3;
  }
  70% {
    transform: scale(1.12);
    opacity: 1;
  }
  100% {
    transform: scale(1);
    opacity: 1;
  }
}

.dl-ring-spin {
  animation: dl-ring-rotate 1.1s linear infinite;
}

.dl-check-pop {
  animation: dl-check-scale 0.28s cubic-bezier(0.22, 1, 0.36, 1) forwards;
}

@media (prefers-reduced-motion: reduce) {
  .dl-ring-spin,
  .dl-check-pop {
    animation: none;
  }
}
</style>