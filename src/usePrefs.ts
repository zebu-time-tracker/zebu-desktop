import { onMounted, onUnmounted, ref, watch, type Ref } from 'vue';
import { setLocalePreference } from './i18n';
import { mergePrefs, PREFS_KEY, readPrefs, type Prefs } from './prefs.ts';

/**
 * This window's copy of the preferences: stored on every change, read again
 * when another window stores them, and applied to the page (theme, language).
 * `apply` is for what only one window should do with them — the popover hands
 * them to Rust.
 */
export function usePrefs(apply: (prefs: Prefs) => void = () => {}): Ref<Prefs> {
    const read = () => {
        try {
            return readPrefs(localStorage.getItem(PREFS_KEY));
        } catch {
            return readPrefs(null);
        }
    };
    const prefs = ref<Prefs>(read());
    watch(
        prefs,
        (p) => {
            try {
                localStorage.setItem(PREFS_KEY, JSON.stringify(p));
            } catch {
                /* private mode */
            }
            if (p.appearance === 'system') delete document.documentElement.dataset.theme;
            else document.documentElement.dataset.theme = p.appearance;
            setLocalePreference(p.language);
            apply(p);
        },
        { deep: true, immediate: true },
    );
    const onStored = (e: StorageEvent) => {
        if (e.key === null || e.key === PREFS_KEY) mergePrefs(prefs.value, read());
    };
    onMounted(() => window.addEventListener('storage', onStored));
    onUnmounted(() => window.removeEventListener('storage', onStored));
    return prefs;
}
