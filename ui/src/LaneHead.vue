<script setup>
import { Avatar, Icon } from "./parts.js";

defineProps({ lane: Object, people: Boolean, shut: Boolean });
defineEmits(["toggle", "show"]);
</script>

<template>
  <div class="lane-head">
    <button :aria-expanded="!shut" @click="$emit('toggle')"><Icon name="down" :class="{ shut }" /><Avatar v-if="people" :name="lane.person" />{{ lane.name }}<span>{{ lane.done }} of {{ lane.total }} done</span></button>
    <button v-if="lane.key" class="link" :aria-label="`Open ${lane.key}`" @click="$emit('show', lane.key)">{{ lane.key }}</button>
  </div>
</template>
