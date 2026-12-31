<script setup lang="ts">
// The app's small symbols, drawn (board #631). They were characters — ■ ▶ ☆ ‹
// › ⤴︎ ✕ × — and a character is a different size and weight in every font,
// and an emoji in some; a drawing is the same everywhere and takes the colour
// of the text beside it.
defineProps<{ name: IconName; size?: number }>();
</script>

<script lang="ts">
const ICONS = {
    play: { fill: true, d: 'M4.2 2.6v10.8a.6.6 0 0 0 .92.5l8.4-5.4a.6.6 0 0 0 0-1L5.12 2.1a.6.6 0 0 0-.92.5Z' },
    stop: { fill: true, d: 'M4.6 3.2h6.8a1.4 1.4 0 0 1 1.4 1.4v6.8a1.4 1.4 0 0 1-1.4 1.4H4.6a1.4 1.4 0 0 1-1.4-1.4V4.6a1.4 1.4 0 0 1 1.4-1.4Z' },
    star: { fill: false, d: 'M8 2.2l1.75 3.6 3.95.55-2.87 2.77.69 3.93L8 11.18l-3.52 1.87.69-3.93L2.3 6.35l3.95-.55L8 2.2Z' },
    starFilled: { fill: true, d: 'M8 2.2l1.75 3.6 3.95.55-2.87 2.77.69 3.93L8 11.18l-3.52 1.87.69-3.93L2.3 6.35l3.95-.55L8 2.2Z' },
    chevronLeft: { fill: false, d: 'M10 3 5 8l5 5' },
    chevronRight: { fill: false, d: 'M6 3l5 5-5 5' },
    close: { fill: false, d: 'M4 4l8 8M12 4l-8 8' },
    plus: { fill: false, d: 'M8 3v10M3 8h10' },
    /** "Go there": to today, or to the day a timer is running on. */
    jump: { fill: false, d: 'M5 11l6-6M6 5h5v5' },
    /** Still open, not invoiced yet: a circle of ten dots. */
    open: { fill: true, d: 'M7.05 2.40a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM10.34 3.47a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM12.38 6.27a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM12.38 9.73a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM10.34 12.53a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM7.05 13.60a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM3.76 12.53a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM1.72 9.73a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM1.72 6.27a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0ZM3.76 3.47a0.95 0.95 0 1 0 1.9 0a0.95 0.95 0 1 0 -1.9 0Z' },
    calendar: { fill: false, d: 'M3.6 3.4h8.8a1.1 1.1 0 0 1 1.1 1.1v7.9a1.1 1.1 0 0 1-1.1 1.1H3.6a1.1 1.1 0 0 1-1.1-1.1V4.5a1.1 1.1 0 0 1 1.1-1.1ZM2.5 6.8h11M5.4 1.9v2.4M10.6 1.9v2.4' },
    lock: { fill: true, d: 'M5.5 7V5.5a2.5 2.5 0 0 1 5 0V7h.4a1.1 1.1 0 0 1 1.1 1.1v4.3a1.1 1.1 0 0 1-1.1 1.1H5.1A1.1 1.1 0 0 1 4 12.4V8.1A1.1 1.1 0 0 1 5.1 7h.4Zm1.3 0h2.4V5.5a1.2 1.2 0 0 0-2.4 0V7Z' },
} as const;
export type IconName = keyof typeof ICONS;
</script>

<template>
    <svg class="icon" viewBox="0 0 16 16" :width="size ?? 12" :height="size ?? 12" aria-hidden="true">
        <path
            :d="ICONS[name].d"
            :fill="ICONS[name].fill ? 'currentColor' : 'none'"
            :stroke="ICONS[name].fill ? 'none' : 'currentColor'"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
        />
    </svg>
</template>

<style scoped>
.icon {
    flex: none;
    display: inline-block;
    vertical-align: -0.12em;
}
</style>
