export type PlatformRole = "user" | "admin";

export type AuthUser = {
  id: string;
  fullName: string;
  email: string;
  platformRole: PlatformRole;
  isActive: boolean;
  createdAt: string;
  updatedAt: string;
};

export type AuthState = {
  status: "loading" | "authenticated" | "unauthenticated";
  accessToken: string | null;
  user: AuthUser | null;
  error: string | null;
};

//GANTI "TRUE" JADI "FALSE" KALO MAU TEST LOGIN ASLI
//KALO MAU MATIIN DEV BYPASS AUTH, GANTI JADI FALSE
export const DEV_BYPASS_AUTH = true;

export const DEV_MOCK_USER: AuthUser = {
  id: "dev-admin-mey",
  fullName: "Mey",
  email: "mey@verisium.local",
  platformRole: "admin",
  isActive: true,
  createdAt: "2026-12-23T00:00:00.000Z",
  updatedAt: "2026-12-23T00:00:00.000Z",
};

let state: AuthState = DEV_BYPASS_AUTH
  ? { status: "unauthenticated", accessToken: null, user: null, error: null }
  : {
      status: "loading",
      accessToken: null,
      user: null,
      error: null,
    };

const listeners = new Set<() => void>();

export function getAuthState(): AuthState {
  return state;
}

export function subscribeToAuthState(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function updateState(nextState: AuthState) {
  state = nextState;
  listeners.forEach((listener) => listener());
}

export function setAuthenticated(accessToken: string, user: AuthUser) {
  updateState({
    status: "authenticated",
    accessToken,
    user,
    error: null,
  });
}

export function updateAuthenticatedUser(user: AuthUser) {
  if (state.status !== "authenticated" || !state.accessToken) return;
  updateState({ ...state, user, error: null });
}

export function setAuthError(error: string) {
  updateState({ ...state, error });
}

export function clearAuthError() {
  if (state.error) updateState({ ...state, error: null });
}

export function clearAuthentication(error: string | null = null) {
  updateState({
    status: "unauthenticated",
    accessToken: null,
    user: null,
    error,
  });
}
