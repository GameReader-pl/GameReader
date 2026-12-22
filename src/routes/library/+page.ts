import { redirect } from "@sveltejs/kit";
import { ROUTES } from "#lib/routes.ts";

// The library is the catalog browser; installed packs live on the session screen.
export const load = ({ url }: { url: URL }) => {
  redirect(
    302,
    url.searchParams.get("import") === "1" ? ROUTES.sessionImport : ROUTES.libraryAvailable,
  );
};
