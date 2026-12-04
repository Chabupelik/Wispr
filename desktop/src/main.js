// frontend/src/main.js
import { createApp } from 'vue';
import { createPinia } from 'pinia';
import App from './App.vue';
import './assets/index.css';

const app = createApp(App);
const pinia = createPinia();

app.config.errorHandler = (err, vm, info) => { console.error('Vue Error:', err, info); };
window.addEventListener('error', e => console.error('Window Error:', e.message));
app.use(pinia);
app.mount('#app');
