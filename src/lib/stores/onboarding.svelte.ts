let requested = $state(false);

export const onboardingStore = {
  get requested() {
    return requested;
  },
  show() {
    requested = true;
  },
  consume() {
    const v = requested;
    requested = false;
    return v;
  },
};
