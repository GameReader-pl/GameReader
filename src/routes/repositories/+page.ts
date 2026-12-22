import { redirect } from "@sveltejs/kit";
import { ROUTES } from "#lib/routes.ts";

// Repositories moved into Settings. Old deep links (including `?add=1`) keep
// working by forwarding to the settings page with the same query.
export const load = ({ url }) => {
  redirect(302, `${ROUTES.repositories}${url.search}`);
};
