//! Estrategias de *prompt caching* por familia, catálogo de precios y *cache warming* selectivo (`OPT-005`).

use crate::ProviderFamily;
use serde::{Deserialize, Serialize};

/// Estrategia nativa de caché soportada por cada familia de proveedores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheStrategy {
    AnthropicCacheControl,
    OpenAiPromptCacheKey,
    GeminiContextCache,
    LocalKvPrefix,
}

/// Tarifas de referencia (USD por millón de tokens) para evaluar ahorro neto de *cache warming*.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CachePricing {
    pub input_per_million_usd: f64,
    pub cache_write_per_million_usd: f64,
    pub cache_read_per_million_usd: f64,
}

/// Catálogo base de estrategias y tarifas embebido para evitar dependencias externas (`OPT-001`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CacheCatalog;

impl CacheCatalog {
    pub const fn strategy_for(family: ProviderFamily) -> CacheStrategy {
        match family {
            ProviderFamily::Anthropic => CacheStrategy::AnthropicCacheControl,
            ProviderFamily::OpenAi => CacheStrategy::OpenAiPromptCacheKey,
            ProviderFamily::Gemini => CacheStrategy::GeminiContextCache,
            ProviderFamily::OpenAiCompatible => CacheStrategy::LocalKvPrefix,
        }
    }

    pub fn pricing_for(family: ProviderFamily, model: &str) -> CachePricing {
        let lower = model.to_ascii_lowercase();
        match family {
            ProviderFamily::Anthropic => {
                if lower.contains("haiku") {
                    CachePricing {
                        input_per_million_usd: 0.80,
                        cache_write_per_million_usd: 1.00,
                        cache_read_per_million_usd: 0.08,
                    }
                } else {
                    CachePricing {
                        input_per_million_usd: 3.00,
                        cache_write_per_million_usd: 3.75,
                        cache_read_per_million_usd: 0.30,
                    }
                }
            }
            ProviderFamily::OpenAi => CachePricing {
                input_per_million_usd: 2.50,
                cache_write_per_million_usd: 2.50,
                cache_read_per_million_usd: 0.625,
            },
            ProviderFamily::Gemini => CachePricing {
                input_per_million_usd: 1.25,
                cache_write_per_million_usd: 1.25,
                cache_read_per_million_usd: 0.3125,
            },
            ProviderFamily::OpenAiCompatible => CachePricing {
                input_per_million_usd: 0.0,
                cache_write_per_million_usd: 0.0,
                cache_read_per_million_usd: 0.0,
            },
        }
    }
}

/// Evalúa si el *cache warming* produce ahorro neto positivo frente a no precalentar (`OPT-005`).
pub fn should_warm_cache(
    prefix_tokens: u64,
    expected_reuse_turns: u32,
    pricing: &CachePricing,
) -> bool {
    if prefix_tokens == 0 || expected_reuse_turns < 2 {
        return false;
    }

    let tokens_m = prefix_tokens as f64 / 1_000_000.0;
    let uncached_cost = tokens_m * pricing.input_per_million_usd * expected_reuse_turns as f64;
    let cached_cost = tokens_m * pricing.cache_write_per_million_usd
        + tokens_m * pricing.cache_read_per_million_usd * (expected_reuse_turns - 1) as f64;

    uncached_cost - cached_cost > 0.0
}
