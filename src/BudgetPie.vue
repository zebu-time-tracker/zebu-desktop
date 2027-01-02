<script setup lang="ts">
import { computed } from 'vue';
import { pie } from './budgetPie';

const props = defineProps<{ pct: number; size?: number }>();
const shape = computed(() => pie(props.pct));
</script>

<template>
    <svg class="pie" viewBox="0 0 16 16" :width="size ?? 12" :height="size ?? 12" aria-hidden="true">
        <!-- the rest of the circle, faint, so a small slice still reads as a part of a whole -->
        <circle v-if="pct < 100" cx="8" cy="8" r="7" stroke-dasharray="1.93 1.45" fill="none" stroke="currentColor" stroke-width="1.1" opacity="0.4" />
        <path :d="shape.d" :stroke-dasharray="shape.dash" fill="none" stroke="currentColor" stroke-width="1.1" />
    </svg>
</template>

<style scoped>
.pie {
    flex: none;
}
</style>
