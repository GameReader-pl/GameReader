<script lang="ts" module>
  import { type VariantProps, tv } from "tailwind-variants";
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";

  export const badgeVariants = tv({
    base: "inline-flex shrink-0 items-center gap-1 rounded-md border border-transparent px-2 py-0.5 text-xs font-medium transition-colors whitespace-nowrap",
    variants: {
      variant: {
        default: "bg-surface text-foreground-muted border-border",
        accent: "bg-accent-soft text-accent border-transparent",
        success: "bg-success/15 text-success border-transparent",
        warning: "bg-warning/15 text-warning border-transparent",
        destructive: "bg-destructive/15 text-destructive border-transparent",
        info: "bg-info/15 text-info border-transparent",
      },
      size: {
        sm: "text-[0.7rem] px-1.5 py-0",
        md: "text-xs px-2 py-0.5",
        lg: "text-sm px-2.5 py-1",
      },
    },
    defaultVariants: { variant: "default", size: "md" },
  });

  export type BadgeVariant = VariantProps<typeof badgeVariants>["variant"];
  export type BadgeSize = VariantProps<typeof badgeVariants>["size"];
  export type BadgeProps = WithElementRef<HTMLAttributes<HTMLSpanElement>> & {
    variant?: BadgeVariant;
    size?: BadgeSize;
  };
</script>

<script lang="ts">
  let {
    class: className,
    variant = "default",
    size = "md",
    ref = $bindable(null),
    children,
    ...restProps
  }: BadgeProps = $props();
</script>

<span
  bind:this={ref}
  data-slot="badge"
  data-variant={variant}
  class={cn(badgeVariants({ variant, size }), className)}
  {...restProps}
>
  {@render children?.()}
</span>
