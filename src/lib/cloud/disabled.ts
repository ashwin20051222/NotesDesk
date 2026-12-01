/**
 * Local-only fallback when no self-hosted cloud backend (Clerk + Supabase) is
 * configured via VITE_CLERK_KEY / VITE_SUPABASE_URL / VITE_SUPABASE_KEY.
 * Performs zero network requests and keeps the app 100% offline/local.
 */

import { t } from '../i18n';
import type { Cloud } from './types';

const notConfigured = () => new Error(t('social.cloud.notSetUp'));

export const disabledCloud: Cloud = {
  async user() {
    return null;
  },
  onAuth() {
    return () => {};
  },
  async signInWith() {
    throw notConfigured();
  },
  cancelSignIn() {},
  async sendEmailCode() {
    throw notConfigured();
  },
  async verifyEmailCode() {
    throw notConfigured();
  },
  async signOut() {},
  async accessToken() {
    return null;
  },
  async myProfile() {
    return null;
  },
  async updateProfile() {
    throw notConfigured();
  },
  async findProfile() {
    return null;
  },
  async friends() {
    return [];
  },
  async requestFriend() {
    throw notConfigured();
  },
  async acceptFriend() {
    throw notConfigured();
  },
  async removeFriend() {
    throw notConfigured();
  },
  async touchPresence() {},
  async sessions() {
    return [];
  },
  async createSession() {
    throw notConfigured();
  },
  async respondSession() {
    throw notConfigured();
  },
  async endSession() {
    throw notConfigured();
  },
  subscribe() {
    return () => {};
  },
  nudges() {
    return { send() {}, stop() {} };
  },
};

