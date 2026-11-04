package com.cloudroom.android

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class AccountApiTest {
    @Test fun registrationAndAuthenticatedProfileUseTheExistingServerContract() = runBlocking {
        val server = MockWebServer()
        server.start()
        try {
            server.enqueue(MockResponse().setBody("""{"token":"test-token","username":"tester","nickname":null,"handle":null}"""))
            val api = AccountApi(server.url("/").toString())
            val account = api.authenticate(true, "tester", "TestPass123")
            assertNull(account.nickname)
            assertNull(account.handle)
            val registration = server.takeRequest()
            assertEquals("/api/register", registration.path)
            assertEquals("POST", registration.method)
            assertEquals("TestPass123", JSONObject(registration.body.readUtf8()).getString("password"))
            server.enqueue(MockResponse().setBody("""{"username":"tester","nickname":"구름","handle":"my_cloud"}"""))
            assertEquals("구름", api.nickname("구름", account.token).nickname)
            val profile = server.takeRequest()
            assertEquals("PUT", profile.method)
            assertEquals("Bearer test-token", profile.getHeader("Authorization"))
            assertEquals("/api/nickname", profile.path)
            server.enqueue(MockResponse().setResponseCode(204))
            api.request("logout", "POST", token = account.token)
            assertEquals("/api/logout", server.takeRequest().path)
        } finally { server.shutdown() }
    }
    @Test fun lockoutAndMalformedResponsesAreReportedWithoutRetryingPasswords() = runBlocking {
        val server = MockWebServer()
        server.start()
        try {
            val api = AccountApi(server.url("/").toString())
            server.enqueue(MockResponse().setResponseCode(429).setBody("""{"error":"locked","retryAfter":180}"""))
            try { api.authenticate(false, "tester", "WrongPass1"); fail("Expected lockout") }
            catch (e: ApiFailure) { assertEquals("locked", e.code); assertEquals(180, e.retryAfter) }
            assertEquals(1, server.requestCount)
            server.enqueue(MockResponse().setBody("not json"))
            try { api.request("me", token = "test"); fail("Expected invalid response") }
            catch (e: ApiFailure) { assertEquals("invalid_response", e.code) }
        } finally { server.shutdown() }
    }
    @Test fun releaseRejectsCleartextBeforeSendingCredentials() = runBlocking {
        val api = AccountApi("http://127.0.0.1:1", allowHttp = false)
        try { api.authenticate(false, "tester", "Test12345"); fail("Expected secure transport check") }
        catch (_: IllegalArgumentException) { }
    }
    @Test fun accountValidationMatchesServerAsciiRulesAndAllowsUnicodeNicknames() {
        assertTrue(AccountRules.username("cloud.room_2"))
        assertFalse(AccountRules.username("Cloud"))
        assertFalse(AccountRules.username("ab"))
        assertTrue(AccountRules.password("Hello123!"))
        assertFalse(AccountRules.password("abcdefgh"))
        assertFalse(AccountRules.password("비밀번호123"))
        assertFalse(AccountRules.handle("a".repeat(17)))
        assertTrue(AccountRules.nickname("구름 ☁️"))
        assertFalse(AccountRules.nickname("x\u202ey"))
    }
    @Test fun stereoPlacementAndPreferenceBoundsHavePredictableEffects() {
        val mono = AudioMix.placement(0, ClientPreferences(spatialAudio = false, channelBalanceEnabled = false))
        assertEquals(0f, mono.pan, 0f)
        val settings = ClientPreferences(channelBalanceEnabled = true, channelBalance = 90)
        assertTrue(AudioMix.placement(0, settings).pan < 0)
        assertTrue(AudioMix.placement(3, settings).pan > 0)
        val parsed = ClientPreferences.parse(JSONObject().put("channelBalance", 999).put("keyboardVolume", 5).put("idleMinutes", -100))
        assertEquals(90, parsed.channelBalance)
        assertEquals(1f, parsed.keyboardVolume)
        assertEquals(30, parsed.idleMinutes)
    }
}
