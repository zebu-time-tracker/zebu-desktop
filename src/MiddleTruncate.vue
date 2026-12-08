<script setup lang="ts">
import { computed } from 'vue';

// A name that, when it does not fit, loses its middle instead of its end:
// "DevOps Data Engin…oject - 2026". Projects and tasks that share a start and
// differ at the end (a year, "Weekend" / "Holiday") stay tellable apart
// (issue 531). The end is kept while the start gives way, so with room to
// spare the two halves read as one name. v-full-text on an ancestor shows the
// whole name on hover once the head (.mt-head) is cut.
const props = withDefaults(defineProps<{ text: string; /** characters kept at the end */ tail?: number }>(), { tail: 10 });

const parts = computed(() => {
    const chars = Array.from(props.text); // whole characters, not UTF-16 halves
    if (chars.length <= props.tail + 4) return null;
    return { head: chars.slice(0, -props.tail).join(''), tail: chars.slice(-props.tail).join('') };
});
</script>

<template>
    <span v-if="parts" class="mt">
        <span class="mt-head">{{ parts.head }}</span>
        <span class="mt-tail">{{ parts.tail }}</span>
    </span>
    <span v-else class="mt-whole">{{ text }}</span>
</template>

<style>
.mt { display: flex; min-width: 0; align-items: baseline; }
.mt-head, .mt-whole { display: block; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: pre; }
/* the end gives way too, but only once the start is gone: never over what follows */
.mt-tail { min-width: 0; flex-shrink: 0.001; overflow: hidden; white-space: pre; }
</style>
