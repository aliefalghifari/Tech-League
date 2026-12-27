import { apiRequest, refreshAccessToken } from "./api";
import {
  DEV_BYPASS_AUTH,
  DEV_MOCK_USER,
  clearAuthError,
  clearAuthentication,
  setAuthenticated,
  updateAuthenticatedUser,
  type AuthUser,
} from "./auth-state";

type RegisterInput = {
  fullName: string;
  email: string;
  password: string;
};

type RegisterResponse = {
  message: string;
  user: AuthUser;
};

type LoginResponse = {
  accessToken: string;
  tokenType: "Bearer";
  expiresIn: number;
  user: AuthUser;
};

type MeResponse = {
  user: AuthUser;
};

export async function register(input: RegisterInput): Promise<RegisterResponse> {
  if (DEV_BYPASS_AUTH) {
    const user: AuthUser = {
      ...DEV_MOCK_USER,
      id: `mock-${Date.now()}`,
      fullName: input.fullName,
      email: input.email,
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    };
    localStorage.setItem("tech-league-mock-account", JSON.stringify({ ...user, password: input.password }));
    clearAuthError();
    return { message: "Akun berhasil dibuat.", user };
  }
  const response = await apiRequest<RegisterResponse>("/api/v1/auth/register", {
    method: "POST",
    body: input,
    credentials: "include",
  });
  clearAuthError();
  return response;
}

export async function signIn(email: string, password: string): Promise<AuthUser> {
  if (DEV_BYPASS_AUTH) {
    const normalizedEmail = email.trim().toLowerCase();
    const savedAccount = localStorage.getItem("tech-league-mock-account");
    const account = savedAccount ? JSON.parse(savedAccount) as AuthUser & { password: string } : null;
    const invalidDemoPassword = normalizedEmail === "mey@verisium.local" && password === "password123";
    if (invalidDemoPassword || !email.includes("@") || password.length < 8 || (account && account.email.toLowerCase() === normalizedEmail && account.password !== password)) {
      throw new Error("Email atau password belum cocok. Coba periksa lagi, ya.");
    }
    const user: AuthUser = account?.email.toLowerCase() === normalizedEmail
      ? account
      : { ...DEV_MOCK_USER, email: email.trim(), fullName: email.split("@")[0] || DEV_MOCK_USER.fullName };
    setAuthenticated("dev-bypass-token", user);
    return user;
  }
  const session = await apiRequest<LoginResponse>("/api/v1/auth/login", {
    method: "POST",
    body: { email, password },
    credentials: "include",
  });
  setAuthenticated(session.accessToken, session.user);
  return session.user;
}

export async function getCurrentUser(): Promise<AuthUser> {
  if (DEV_BYPASS_AUTH) {
    updateAuthenticatedUser(DEV_MOCK_USER);
    return DEV_MOCK_USER;
  }
  const response = await apiRequest<MeResponse>("/api/v1/auth/me", {
    method: "GET",
    authenticated: true,
    credentials: "include",
  });
  updateAuthenticatedUser(response.user);
  return response.user;
}

export async function restoreSession(): Promise<AuthUser> {
  if (DEV_BYPASS_AUTH) {
    setAuthenticated("dev-bypass-token", DEV_MOCK_USER);
    return DEV_MOCK_USER;
  }
  const session = await refreshAccessToken();
  return session.user;
}

export async function signOut(): Promise<void> {
  if (DEV_BYPASS_AUTH) {
    clearAuthentication();
    return;
  }
  await apiRequest<void>("/api/v1/auth/logout", {
    method: "POST",
    authenticated: true,
    credentials: "include",
  });
  clearAuthentication();
}
