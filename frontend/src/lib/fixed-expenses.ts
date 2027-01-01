import { apiRequest } from "./api";

export type FixedExpenseFrequency = "weekly" | "monthly" | "yearly";
export type FixedExpenseReminderStatus = "pending" | "overdue" | "confirmed";

export type FixedExpenseTemplate = {
  id: string;
  storeId: string;
  name: string;
  estimatedAmount: number;
  expenseCategoryId: string;
  cycleStartDate: string; // YYYY-MM-DD
  frequency: FixedExpenseFrequency;
  isActive: boolean;
  createdAt: string;
  updatedAt: string;
};

export type FixedExpenseTemplateListResponse = {
  data: FixedExpenseTemplate[];
};

export type CreateFixedExpenseTemplateRequest = {
  name: string;
  estimatedAmount: number;
  expenseCategoryId: string;
  cycleStartDate: string; // YYYY-MM-DD
  frequency: FixedExpenseFrequency;
};

export type UpdateFixedExpenseTemplateRequest = Partial<CreateFixedExpenseTemplateRequest>;

export type FixedExpenseReminder = {
  id: string;
  storeId: string;
  templateId: string;
  dueDate: string; // YYYY-MM-DD
  snapshotName: string;
  snapshotEstimatedAmount: number;
  snapshotExpenseCategoryId: string;
  status: FixedExpenseReminderStatus;
  actualTransactionId: string | null;
  confirmedAt: string | null;
  createdAt: string;
  updatedAt: string;
};

export type FixedExpenseReminderListMeta = {
  total: number;
  today: string; // YYYY-MM-DD
  timezone: string;
};

export type FixedExpenseReminderListResponse = {
  data: FixedExpenseReminder[];
  meta: FixedExpenseReminderListMeta;
};

export type ConfirmFixedExpenseReminderRequest = {
  actualAmount: number;
  transactionDate: string; // YYYY-MM-DD
  description: string;
  accountId: string;
};

export type FinancialCategory = {
  id: string;
  storeId: string;
  name: string;
  transactionType: "income" | "expense";
  expenseType: "fixed" | "variable" | null;
  isSystem: boolean;
  isActive: boolean;
  isDefault: boolean;
  createdAt: string;
  updatedAt: string;
};

export type FinancialCategoryListResponse = {
  data: FinancialCategory[];
};

export type FinancialAccount = {
  id: string;
  storeId: string;
  name: string;
  accountType: "cash" | "bank" | "ewallet";
  openingBalance: number;
  openingBalanceAt: string;
  isActive: boolean;
  isDefault: boolean;
  createdAt: string;
  updatedAt: string;
};

export type FinancialAccountListResponse = {
  data: FinancialAccount[];
};

function storePath(storeId: string): string {
  return `/api/v1/stores/${encodeURIComponent(storeId)}`;
}

// FIN-03A: Fixed expense templates
export function listFixedExpenseTemplates(
  storeId: string,
): Promise<FixedExpenseTemplateListResponse> {
  return apiRequest<FixedExpenseTemplateListResponse>(
    `${storePath(storeId)}/fixed-expense-templates`,
    { method: "GET", authenticated: true },
  );
}

export function getFixedExpenseTemplate(
  storeId: string,
  templateId: string,
): Promise<FixedExpenseTemplate> {
  return apiRequest<FixedExpenseTemplate>(
    `${storePath(storeId)}/fixed-expense-templates/${encodeURIComponent(templateId)}`,
    { method: "GET", authenticated: true },
  );
}

export function createFixedExpenseTemplate(
  storeId: string,
  payload: CreateFixedExpenseTemplateRequest,
): Promise<FixedExpenseTemplate> {
  return apiRequest<FixedExpenseTemplate>(
    `${storePath(storeId)}/fixed-expense-templates`,
    { method: "POST", authenticated: true, body: payload },
  );
}

export function updateFixedExpenseTemplate(
  storeId: string,
  templateId: string,
  payload: UpdateFixedExpenseTemplateRequest,
): Promise<FixedExpenseTemplate> {
  return apiRequest<FixedExpenseTemplate>(
    `${storePath(storeId)}/fixed-expense-templates/${encodeURIComponent(templateId)}`,
    { method: "PATCH", authenticated: true, body: payload },
  );
}

export function activateFixedExpenseTemplate(
  storeId: string,
  templateId: string,
): Promise<FixedExpenseTemplate> {
  return apiRequest<FixedExpenseTemplate>(
    `${storePath(storeId)}/fixed-expense-templates/${encodeURIComponent(templateId)}/activate`,
    { method: "POST", authenticated: true },
  );
}

export function deactivateFixedExpenseTemplate(
  storeId: string,
  templateId: string,
): Promise<FixedExpenseTemplate> {
  return apiRequest<FixedExpenseTemplate>(
    `${storePath(storeId)}/fixed-expense-templates/${encodeURIComponent(templateId)}/deactivate`,
    { method: "POST", authenticated: true },
  );
}

// FIN-03A: Fixed expense reminders
export function listFixedExpenseReminders(
  storeId: string,
  status?: FixedExpenseReminderStatus,
): Promise<FixedExpenseReminderListResponse> {
  const query = status ? `?status=${encodeURIComponent(status)}` : "";
  return apiRequest<FixedExpenseReminderListResponse>(
    `${storePath(storeId)}/fixed-expense-reminders${query}`,
    { method: "GET", authenticated: true },
  );
}

export function getFixedExpenseReminder(
  storeId: string,
  reminderId: string,
): Promise<FixedExpenseReminder> {
  return apiRequest<FixedExpenseReminder>(
    `${storePath(storeId)}/fixed-expense-reminders/${encodeURIComponent(reminderId)}`,
    { method: "GET", authenticated: true },
  );
}

export function confirmFixedExpenseReminder(
  storeId: string,
  reminderId: string,
  payload: ConfirmFixedExpenseReminderRequest,
): Promise<FixedExpenseReminder> {
  return apiRequest<FixedExpenseReminder>(
    `${storePath(storeId)}/fixed-expense-reminders/${encodeURIComponent(reminderId)}/confirm`,
    { method: "POST", authenticated: true, body: payload },
  );
}

// FIN-07: Active fixed expense categories
export function listActiveFixedExpenseCategories(
  storeId: string,
): Promise<FinancialCategoryListResponse> {
  return apiRequest<FinancialCategoryListResponse>(
    `${storePath(storeId)}/financial-categories?transactionType=expense&expenseType=fixed&isActive=true`,
    { method: "GET", authenticated: true },
  );
}

// FIN-05: Active financial accounts
export function listActiveFinancialAccounts(
  storeId: string,
): Promise<FinancialAccountListResponse> {
  return apiRequest<FinancialAccountListResponse>(
    `${storePath(storeId)}/financial-accounts?isActive=true`,
    { method: "GET", authenticated: true },
  );
}
