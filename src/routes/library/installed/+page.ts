import { redirect } from "@sveltejs/kit";
import { ROUTES } from "#lib/routes.ts";

// Installed packs are listed and managed on the session screen; the former
// "Moja Biblioteka" tab forwards there so old links and tray routes still land.
export const load = () => {
  redirect(302, ROUTES.session);
};
