<script lang="ts">
  import { goto } from "$app/navigation";
  import { ROUTES } from "$lib/routes";

  $effect(() => {
    goto(ROUTES.session, { replaceState: true });
  });
</script>

<p class="text-muted-foreground">Przekierowywanie…</p>
