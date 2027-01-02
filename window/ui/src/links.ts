// The phone apps the last screen suggests. One place to change: when the iPhone and iPad app is
// published, put its address in `ios.url` and the card shows a link instead of "Coming soon".

export const PHONE_APPS: { android: { url: string }; ios: { url: string | null } } = {
  android: { url: 'https://github.com/skyctl-space/skyctl-android/releases' },
  ios: { url: null },
};
