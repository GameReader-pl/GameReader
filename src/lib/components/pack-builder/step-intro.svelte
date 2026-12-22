<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    title,
    description,
    side,
  }: {
    title: string;
    description: string;
    /** Optional trailing slot for stage-level status chips. */
    side?: Snippet;
  } = $props();
</script>

<!-- The stage title is the first mark on the screen: the stepper above already
     numbers the stage, so an eyebrow would repeat it in smaller type. -->
<header class="studio-intro">
  <div class="studio-intro-main">
    <h2>{title}</h2>
    <p>{description}</p>
  </div>
  {#if side}
    <div class="studio-intro-side">{@render side()}</div>
  {/if}
</header>
