import { getCurrentWindow } from '@tauri-apps/api/window';
import { createApp } from 'vue';
import App from './App.vue';
import IdlePrompt from './IdlePrompt.vue';
import Insights from './Insights.vue';
import Settings from './Settings.vue';
import { isApplePlatform } from './entryForm';
import { i18n } from './i18n';
import './fonts.css';
import './style.css';
import './settings.css';
import './mac.css';

// One bundle, four windows: the idle prompt, the insights panel and Settings
// are their own windows (created in src-tauri/src/lib.rs) so none is clipped
// by the timer list's tiny frame. The label says which one we are; the hash is the
// fallback for `npm run dev` in a plain browser, where there is no Tauri to
// ask.
let label = '';
try {
    label = getCurrentWindow().label;
} catch {
    /* not running inside Tauri */
}
const route =
    label === 'idle' || location.hash === '#idle'
        ? 'idle'
        : label === 'insights' || location.hash === '#insights'
          ? 'insights'
          : label === 'settings' || location.hash.startsWith('#settings')
            ? 'settings'
            : 'main';
if (route !== 'main') document.documentElement.dataset.window = route;
// src/mac.css: on a Mac the windows are drawn the way the system draws its own
const platform = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform || navigator.platform;
if (isApplePlatform(platform)) document.documentElement.dataset.platform = 'mac';

createApp(route === 'idle' ? IdlePrompt : route === 'insights' ? Insights : route === 'settings' ? Settings : App)
    .use(i18n)
    .mount('#app');
