<template>
  <div class="w-full h-full bg-[#282a2d]/95 backdrop-blur-2xl flex flex-col font-sans select-none overflow-hidden rounded-lg border border-[#3b3e41] shadow-2xl text-zinc-300">
    <!-- Header -->
    <div class="flex items-center justify-between px-3.5 py-3 border-b border-[#3b3e41] bg-[#2c2e31]/90">
      <div class="flex items-center space-x-2 pointer-events-none">
        <div class="w-6 h-6 rounded-lg bg-[#3b3e41] flex items-center justify-center text-zinc-400">
          <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 16v1a3 3 0 003 3h10a3 3 0 003-3v-1m-4-4l-4 4m0 0l-4-4m4 4V4" />
          </svg>
        </div>
        <span class="font-medium text-xs text-zinc-200">Загрузки</span>
        <span 
          v-if="downloads.length > 0"
          class="text-[10px] font-bold px-1.5 py-0.5 rounded-full bg-[#3b3e41] text-zinc-400"
        >
          {{ downloads.length }}
        </span>
      </div>

      <div class="flex items-center space-x-1.5">
        <button 
          v-if="downloads.length > 0"
          @click="clearDownloads" 
          class="flex items-center space-x-1 text-[11px] text-zinc-400 hover:text-red-400 hover:bg-red-500/10 px-2 py-1 rounded-lg transition-all"
          title="Очистить список"
        >
          <svg class="w-3 h-3" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 7l-.867 12.142A2 2 0 0116.138 21H7.862a2 2 0 01-1.995-1.858L5 7m5 4v6m4-6v6m1-10V4a1 1 0 00-1-1h-4a1 1 0 00-1 1v3M4 7h16" />
          </svg>
          <span>Очистить</span>
        </button>
        <button 
          @click="closeWidget" 
          class="w-6 h-6 flex items-center justify-center text-zinc-400 hover:text-zinc-100 hover:bg-[#545454] rounded-lg transition-colors"
          title="Закрыть"
        >
          <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M6 18L18 6M6 6l12 12" />
          </svg>
        </button>
      </div>
    </div>

    <!-- Список файлов -->
    <div class="flex-1 overflow-y-auto space-y-1.5 p-2 bg-[#282a2d]/50 custom-scrollbar">
      <!-- Empty State -->
      <div v-if="downloads.length === 0" class="h-full min-h-[300px] flex flex-col items-center justify-center text-center p-6 space-y-3">
        <div class="w-12 h-12 rounded-2xl bg-[#1f2020] border border-[#3b3e41] flex items-center justify-center text-zinc-500 shadow-inner">
          <svg class="w-6 h-6 stroke-[1.5]" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" d="M7 16a4 4 0 01-.88-7.903A5 5 0 1115.9 6L16 6a5 5 0 011 9.9M9 19l3 3m0 0l3-3m-3 3V10" />
          </svg>
        </div>
        <div>
          <p class="text-xs font-medium text-zinc-300">Нет загрузок</p>
          <p class="text-[11px] text-zinc-500 mt-0.5 max-w-[220px]">Скачанные файлы появятся здесь с размером и статусом</p>
        </div>
      </div>

      <!-- File item card -->
      <div 
        v-for="item in downloads" 
        :key="item.id"
        @click="item.status === 'completed' ? openDownloadedFile(item.path) : null"
        class="p-2.5 bg-[#323437] hover:bg-[#3a3c40] border border-[#3b3e41] hover:border-[#4c5056] rounded-xl transition-colors duration-150 group"
        :class="{ 'cursor-pointer': item.status === 'completed' }"
      >
        <div class="flex items-center gap-2.5 min-w-0">
          <!-- File Category Icon + Live State Indicator -->
          <div 
            class="w-9 h-9 rounded-xl flex items-center justify-center shrink-0 border relative"
            :class="getFileTheme(item.filename)"
          >
            <!-- Executable / App -->
            <svg v-if="getFileType(item.filename) === 'app'" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 3v2m6-2v2M9 19v2m6-2v2M5 9H3m2 6H3m18-6h-2m2 6h-2M7 19h10a2 2 0 002-2V7a2 2 0 00-2-2H7a2 2 0 00-2 2v10a2 2 0 002 2zM9 9h6v6H9V9z" />
            </svg>
            <!-- Archive -->
            <svg v-else-if="getFileType(item.filename) === 'archive'" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 8h14M5 8a2 2 0 110-4h14a2 2 0 110 4M5 8v10a2 2 0 002 2h10a2 2 0 002-2V8m-9 4h4" />
            </svg>
            <!-- Media / Video / Audio -->
            <svg v-else-if="getFileType(item.filename) === 'media'" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M14.752 11.168l-3.197-2.132A1 1 0 0010 9.87v4.263a1 1 0 001.555.832l3.197-2.132a1 1 0 000-1.664z" />
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
            </svg>
            <!-- Image -->
            <svg v-else-if="getFileType(item.filename) === 'image'" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 16l4.586-4.586a2 2 0 012.828 0L16 16m-2-2l1.586-1.586a2 2 0 012.828 0L20 14m-6-6h.01M6 20h12a2 2 0 002-2V6a2 2 0 00-2-2H6a2 2 0 00-2 2v12a2 2 0 002 2z" />
            </svg>
            <!-- Presentation (PPT / PPTX) -->
            <svg v-else-if="getFileType(item.filename) === 'presentation'" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 12l3-3 3 3 4-4M8 21l4-4 4 4M3 4h18M4 4h16v12a1 1 0 01-1 1H5a1 1 0 01-1-1V4z" />
            </svg>
            <!-- Spreadsheet (XLS / XLSX / CSV) -->
            <svg v-else-if="getFileType(item.filename) === 'sheet'" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 10h18M3 14h18m-9-4v8m-7 0h14a2 2 0 002-2V8a2 2 0 00-2-2H5a2 2 0 00-2 2v8a2 2 0 002 2z" />
            </svg>
            <!-- PDF / Document -->
            <svg v-else-if="getFileType(item.filename) === 'pdf' || getFileType(item.filename) === 'doc'" class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 12h6m-6 4h6m2 5H7a2 2 0 01-2-2V5a2 2 0 012-2h5.586a1 1 0 01.707.293l5.414 5.414a1 1 0 01.293.707V19a2 2 0 01-2 2z" />
            </svg>
            <!-- Generic File -->
            <svg v-else class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 21h10a2 2 0 002-2V9.414a1 1 0 00-.293-.707l-5.414-5.414A1 1 0 0012.586 3H7a2 2 0 00-2 2v14a2 2 0 002 2z" />
            </svg>

            <!-- Status corner badge -->
            <span
              v-if="item.status === 'completed'"
              class="w-3.5 h-3.5 rounded-full bg-emerald-500 text-zinc-950 flex items-center justify-center absolute -bottom-1 -right-1 ring-2 ring-[#323437]"
              title="Готово"
            >
              <svg class="w-2.5 h-2.5" fill="none" viewBox="0 0 24 24" stroke="currentColor">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="3.5" d="M5 13l4 4L19 7" />
              </svg>
            </span>
            <span
              v-else-if="item.status === 'error'"
              class="w-3.5 h-3.5 rounded-full bg-red-500 text-white flex items-center justify-center absolute -bottom-1 -right-1 ring-2 ring-[#323437]"
              title="Ошибка"
            >
              <svg class="w-2.5 h-2.5" fill="none" viewBox="0 0 24 24" stroke="currentColor">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="3" d="M6 18L18 6M6 6l12 12" />
              </svg>
            </span>
            <span
              v-else
              class="w-3.5 h-3.5 rounded-full bg-[#202124] flex items-center justify-center absolute -bottom-1 -right-1 ring-2 ring-[#323437]"
            >
              <span class="w-2 h-2 border-[1.5px] border-emerald-400 border-t-transparent rounded-full animate-spin"></span>
            </span>
          </div>

          <!-- Filename + Metadata -->
          <div class="flex-1 min-w-0">
            <div class="filename-split text-[12.5px] font-medium text-zinc-100 leading-snug" :title="item.filename">
              <span class="filename-stem">{{ splitFilename(item.filename).stem }}</span><span v-if="splitFilename(item.filename).ext" class="filename-ext text-zinc-300">{{ splitFilename(item.filename).ext }}</span>
            </div>

            <div class="flex items-center flex-wrap gap-x-1.5 gap-y-0.5 text-[10.5px] text-zinc-400 mt-1 min-w-0">
              <span
                v-if="getExtBadge(item.filename)"
                class="text-[9px] font-semibold uppercase tracking-wide px-1.5 py-[1px] rounded bg-[#232528] text-zinc-300 border border-[#44484d] shrink-0"
              >
                {{ getExtBadge(item.filename) }}
              </span>

              <template v-if="item.status === 'downloading'">
                <span class="text-emerald-400 font-medium truncate">
                  <template v-if="item.totalBytes > 0">
                    {{ formatBytes(item.receivedBytes) }} / {{ formatBytes(item.totalBytes) }} • {{ getPercent(item) }}%
                  </template>
                  <template v-else-if="item.receivedBytes > 0">
                    {{ formatBytes(item.receivedBytes) }} • Загружается...
                  </template>
                  <template v-else>
                    Загружается...
                  </template>
                </span>
              </template>

              <template v-else-if="item.status === 'error'">
                <span class="text-red-400 font-medium">Ошибка</span>
                <span class="text-zinc-600">•</span>
                <span>{{ item.time }}</span>
              </template>

              <template v-else>
                <span class="text-emerald-400 font-medium">Готово</span>
                <template v-if="getDisplayBytes(item) > 0">
                  <span class="text-zinc-600">•</span>
                  <span class="text-zinc-300 font-medium">{{ formatBytes(getDisplayBytes(item)) }}</span>
                </template>
                <span class="text-zinc-600">•</span>
                <span>{{ item.time }}</span>
              </template>
            </div>
          </div>

          <!-- Compact Icon Action Buttons -->
          <div class="flex items-center space-x-1 shrink-0" @click.stop>
            <button 
              v-if="item.status === 'completed'"
              @click="openDownloadedFile(item.path)" 
              class="w-7 h-7 flex items-center justify-center bg-[#3b3e41]/80 hover:bg-emerald-500/20 text-zinc-300 hover:text-emerald-300 border border-transparent hover:border-emerald-500/30 rounded-lg transition-colors"
              title="Открыть файл"
            >
              <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M10 6H6a2 2 0 00-2 2v10a2 2 0 002 2h10a2 2 0 002-2v-4M14 4h6m0 0v6m0-6L10 14" />
              </svg>
            </button>
            <button 
              @click="showDownloadedFileInFolder(item.path)" 
              class="w-7 h-7 flex items-center justify-center bg-[#3b3e41]/60 hover:bg-[#4a4d51] text-zinc-400 hover:text-zinc-100 rounded-lg transition-colors"
              title="Показать в папке"
            >
              <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z" />
              </svg>
            </button>
          </div>
        </div>

        <!-- Thin live progress bar while downloading -->
        <div
          v-if="item.status === 'downloading'"
          class="w-full h-1 bg-[#222427] rounded-full overflow-hidden mt-2"
        >
          <div
            v-if="item.totalBytes > 0"
            class="h-full bg-emerald-400 rounded-full transition-[width] duration-150 ease-out"
            :style="{ width: `${getPercent(item)}%` }"
          ></div>
          <div
            v-else
            class="h-full w-2/5 bg-emerald-400/90 rounded-full dl-bar-indeterminate"
          ></div>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { ref, onMounted, onUnmounted } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

const downloads = ref([]);
const appWindow = getCurrentWindow();
let channel = null;

onMounted(async () => {
  channel = new BroadcastChannel('downloads-channel');
  channel.onmessage = (e) => {
    if (e.data.type === 'sync') {
      downloads.value = e.data.data || [];
    } else if (e.data.type === 'close-widget') {
      closeWidget();
    }
  };

  channel.postMessage({ type: 'request-sync' });
  window.addEventListener('keydown', handleKeydown);
});

onUnmounted(() => {
  if (channel) {
    channel.close();
  }
  window.removeEventListener('keydown', handleKeydown);
});

const handleKeydown = (e) => {
  if (e.key === 'Escape') {
    closeWidget();
  }
};

const closeWidget = () => {
  invoke('native_hide_widget', { label: 'downloads-widget' }).catch(() => appWindow.hide());
  if (channel) {
    channel.postMessage({ type: 'widget-closed' });
  }
};

const clearDownloads = () => {
  downloads.value = [];
  if (channel) {
    channel.postMessage({ type: 'clear' });
  }
};

const splitFilename = (filename) => {
  const name = filename || 'file';
  const dotIdx = name.lastIndexOf('.');
  if (dotIdx <= 0 || dotIdx === name.length - 1 || name.length - dotIdx > 10) {
    return { stem: name, ext: '' };
  }
  return {
    stem: name.slice(0, dotIdx),
    ext: name.slice(dotIdx),
  };
};

const getExtBadge = (filename) => {
  const { ext } = splitFilename(filename);
  return ext ? ext.slice(1).toUpperCase() : '';
};

const formatBytes = (bytes) => {
  const b = Number(bytes) || 0;
  if (b <= 0) return '0 Б';
  if (b < 1024) return `${b} Б`;
  const kb = b / 1024;
  if (kb < 1024) return `${kb >= 100 ? Math.round(kb) : kb.toFixed(1)} КБ`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb >= 100 ? Math.round(mb) : mb.toFixed(1)} МБ`;
  const gb = mb / 1024;
  return `${gb.toFixed(2)} ГБ`;
};

const getDisplayBytes = (item) => {
  return Math.max(Number(item?.totalBytes) || 0, Number(item?.receivedBytes) || 0);
};

const getPercent = (item) => {
  const tot = Number(item?.totalBytes) || 0;
  const rec = Number(item?.receivedBytes) || 0;
  if (tot <= 0) return 0;
  return Math.max(2, Math.min(100, Math.round((rec / tot) * 100)));
};

const getFileType = (filename) => {
  const ext = filename?.split('.').pop()?.toLowerCase();
  if (['exe', 'msi', 'bat', 'cmd', 'ps1'].includes(ext)) return 'app';
  if (['zip', 'rar', '7z', 'tar', 'gz'].includes(ext)) return 'archive';
  if (['mp4', 'mkv', 'avi', 'mov', 'webm', 'mp3', 'wav', 'flac', 'ogg'].includes(ext)) return 'media';
  if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'ico', 'bmp'].includes(ext)) return 'image';
  if (['ppt', 'pptx', 'odp', 'key'].includes(ext)) return 'presentation';
  if (['xls', 'xlsx', 'csv', 'ods'].includes(ext)) return 'sheet';
  if (ext === 'pdf') return 'pdf';
  if (['doc', 'docx', 'txt', 'md', 'rtf', 'odt', 'json', 'xml'].includes(ext)) return 'doc';
  return 'file';
};

const getFileTheme = (filename) => {
  const type = getFileType(filename);
  switch (type) {
    case 'app':
      return 'bg-[#2c3f36] border-[#3d6350] text-emerald-300';
    case 'archive':
      return 'bg-[#423926] border-[#665636] text-amber-300';
    case 'media':
      return 'bg-[#392e4d] border-[#59467a] text-purple-300';
    case 'image':
      return 'bg-[#28394c] border-[#3b5778] text-blue-300';
    case 'presentation':
      return 'bg-[#473128] border-[#724a38] text-orange-300';
    case 'sheet':
      return 'bg-[#253f34] border-[#386552] text-emerald-300';
    case 'pdf':
      return 'bg-[#472b31] border-[#733f4a] text-rose-300';
    case 'doc':
      return 'bg-[#273d4a] border-[#385d73] text-sky-300';
    default:
      return 'bg-[#3b3e41] border-[#4a4d51] text-zinc-400';
  }
};

const openDownloadedFile = async (path) => {
  if (!path) return;
  try {
    await invoke('native_open_path', { path });
  } catch (e) {
    console.error('Ошибка открытия файла:', e);
  }
};

const showDownloadedFileInFolder = async (path) => {
  if (!path) return;
  try {
    await invoke('native_show_in_folder', { path });
  } catch (e) {
    console.error('Ошибка показа файла в папке:', e);
  }
};
</script>

<style scoped>
.filename-split {
  display: flex;
  min-inline-size: 0;
  white-space: nowrap;
}
.filename-stem {
  overflow: hidden;
  text-overflow: ellipsis;
  min-inline-size: 0;
}
.filename-ext {
  flex-shrink: 0;
}

@keyframes dl-slide {
  0% {
    transform: translateX(-100%);
  }
  100% {
    transform: translateX(350%);
  }
}

.dl-bar-indeterminate {
  animation: dl-slide 1.2s ease-in-out infinite;
}

@media (prefers-reduced-motion: reduce) {
  .dl-bar-indeterminate {
    animation: none;
    width: 100%;
    opacity: 0.6;
  }
}

.custom-scrollbar::-webkit-scrollbar {
  width: 5px;
}
.custom-scrollbar::-webkit-scrollbar-track {
  background: transparent;
}
.custom-scrollbar::-webkit-scrollbar-thumb {
  background: #3b3e41;
  border-radius: 9999px;
}
.custom-scrollbar::-webkit-scrollbar-thumb:hover {
  background: #4a4d51;
}
</style>
