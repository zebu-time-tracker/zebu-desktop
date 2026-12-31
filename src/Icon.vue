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
    /** Hours not invoiced yet: a dotted hourglass. */
    hourglass: {
        fill: false,
        thin: true,
        d: 'M2.13 0.75H1.25L1.95 1.48M3.88 0.75H5.63M7.38 0.75H9.13M10.88 0.75H12.63M14.38 0.75H15.25L14.53 1.48M13.08 2.92L11.63 4.38M10.18 5.83L8.73 7.28M7.28 8.72L5.83 10.18M4.38 11.62L2.93 13.07M1.48 14.53L0.75 15.25H1.66M3.47 15.25H5.28M7.09 15.25H8.91M10.72 15.25H12.53M14.34 15.25H15.25L14.55 14.53M13.15 13.07L11.75 11.62M10.35 10.18L8.95 8.72M7.55 7.28L6.15 5.83M4.75 4.38L3.35 2.92',
    },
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
            :stroke-width="'thin' in ICONS[name] ? 1.1 : 1.7"
            :stroke-linecap="'thin' in ICONS[name] ? 'butt' : 'round'"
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
