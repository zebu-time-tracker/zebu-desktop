<script setup lang="ts">
// The notes of one or more releases, newest first: the "What's new" sheet and
// the update prompt both show them.
import { useI18n } from 'vue-i18n';
import type { Release } from './releaseLog';

defineProps<{ releases: Release[]; /** the running version, marked in the list */ current?: string }>();
const { t, locale } = useI18n();
const day = (date: string) => (date ? new Intl.DateTimeFormat(locale.value, { dateStyle: 'medium', timeZone: 'UTC' }).format(new Date(`${date}T00:00:00Z`)) : '');
</script>

<template>
    <div class="release-notes" tabindex="0">
        <section v-for="release in releases" :key="release.version">
            <h3>
                {{ release.version }}
                <span v-if="release.version === current" class="installed">{{ t('update.installed') }}</span>
                <time v-if="release.date" :datetime="release.date">{{ day(release.date) }}</time>
            </h3>
            <!-- the notes are written in English only -->
            <ul lang="en">
                <li v-for="note in release.notes" :key="note">{{ note }}</li>
            </ul>
        </section>
    </div>
</template>

<style scoped>
.release-notes {
    min-height: 0;
    max-height: 300px;
    overflow-y: auto;
    /* the scrollbar gets the sheet's margin, not the text's */
    margin-right: -12px;
    padding-right: 12px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    user-select: text;
}
.release-notes:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 4px;
    border-radius: 4px;
}
h3 {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 0 0 4px;
    font-size: 12px;
    font-weight: 600;
}
time {
    margin-left: auto;
    color: var(--muted);
    font-size: 11px;
    font-weight: 400;
}
.installed {
    color: var(--accent);
    font-size: 11px;
    font-weight: 400;
}
ul {
    margin: 0;
    padding-left: 16px;
    font-size: 12px;
    line-height: 1.45;
}
</style>
