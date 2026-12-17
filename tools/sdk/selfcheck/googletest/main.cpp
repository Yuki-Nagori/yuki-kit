#include <gtest/gtest.h>
#ifdef WITH_MOCK
#include <gmock/gmock.h>

struct Clock {
  MOCK_METHOD(int, Now, (), (const));
};

TEST(GoogleMockSdk, DispatchesExpectedCall) {
  Clock clock;
  EXPECT_CALL(clock, Now()).WillOnce(testing::Return(42));
  EXPECT_EQ(clock.Now(), 42);
}
#endif

TEST(GoogleTestSdk, LinksAndRuns) { EXPECT_EQ(2 + 2, 4); }

#ifdef OWN_MAIN
int main(int argc, char** argv) {
#ifdef WITH_MOCK
  testing::InitGoogleMock(&argc, argv);
#else
  testing::InitGoogleTest(&argc, argv);
#endif
  return RUN_ALL_TESTS();
}
#endif
