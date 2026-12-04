// frontend/src/stores/browser.store.js
import { defineStore } from 'pinia';
import { ref } from 'vue';

export const useBrowserStore = defineStore('browser', () => {
  let tabIdCounter = 0;
  const generateTabId = () => `${Date.now()}_${tabIdCounter++}`;

  const createTabObject = (url = '', openerTabId = null) => ({
    id: generateTabId(),
    url,
    title: 'Новая вкладка',
    favicon: '',
    isLoading: !!(url && url !== 'about:blank'),
    hasCommittedPage: false,
    openerTabId,
  });

  const tabs = ref([createTabObject('')]);
  const activeTabId = ref(tabs.value[0].id);

  const addTab = (url = '', openerTabId = null) => {
    const newTab = createTabObject(url, openerTabId);
    tabs.value.push(newTab);
    activeTabId.value = newTab.id;
    return newTab;
  };

  const closeTab = (id, preferOpener = false) => {
    const index = tabs.value.findIndex(t => t.id === id);
    if (index === -1) return;

    const closingTab = tabs.value[index];
    tabs.value.splice(index, 1);

    if (tabs.value.length === 0) {
      addTab('');
    } else if (activeTabId.value === id) {
      if (preferOpener && closingTab.openerTabId) {
        const opener = tabs.value.find(t => t.id === closingTab.openerTabId);
        if (opener) {
          activeTabId.value = opener.id;
          return;
        }
      }
      activeTabId.value = tabs.value[Math.max(0, index - 1)].id;
    }
  };

  const moveTab = (fromIndex, toIndex) => {
    if (
      fromIndex === toIndex ||
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= tabs.value.length ||
      toIndex >= tabs.value.length
    ) {
      return;
    }
    const [moved] = tabs.value.splice(fromIndex, 1);
    tabs.value.splice(toIndex, 0, moved);
  };

  const setActiveTab = (id) => {
    activeTabId.value = id;
  };

  // Сбрасывает вкладки в памяти при выходе из аккаунта.
  const clearUserSession = () => {
    tabs.value = [createTabObject('')];
    activeTabId.value = tabs.value[0].id;
  };

  const restoreTabs = (savedTabs) => {
    if (!Array.isArray(savedTabs) || savedTabs.length === 0) return;
    tabs.value = savedTabs.map(t => ({
      ...createTabObject(t.url || ''),
      title: t.title || 'Новая вкладка',
      isLoading: false,
    }));
    activeTabId.value = tabs.value[0].id;
  };

  return { tabs, activeTabId, addTab, closeTab, moveTab, setActiveTab, clearUserSession, restoreTabs };
});
