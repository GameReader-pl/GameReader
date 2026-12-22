<script lang="ts">
  import { goto } from "$app/navigation";
  import { ROUTES } from "#lib/routes.ts";

  $effect(() => {
    goto(ROUTES.settingsSystem, { replaceState: true });
  });
</script>
